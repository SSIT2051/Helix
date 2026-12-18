// Helix community API. Supabase owns accounts; this Worker owns posts,
// comments, votes and reports in D1. The Worker verifies Supabase's ES256 JWT
// with the project's JWKS, so it needs no service-role key.

interface Env {
  DB: D1Database;
  SUPABASE_URL: string;
  SUPABASE_ANON_KEY: string;
  ALLOWED_ORIGINS: string;
}

interface AuthUser {
  id: string;
  username: string;
}

interface Jwk {
  kid: string;
  kty: string;
  crv: string;
  x: string;
  y: string;
  alg: string;
}

let jwks: { at: number; keys: Jwk[] } | null = null;

const MAX_TITLE = 120;
const MAX_BODY = 10_000;
const MAX_COMMENT = 5_000;
const PAGE = 20;

const json = (body: unknown, status = 200, headers: HeadersInit = {}) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json; charset=utf-8", ...headers },
  });

const text = (value: unknown, max: number) =>
  typeof value === "string" ? value.trim().slice(0, max) : "";

const now = () => Math.floor(Date.now() / 1000);

const decodeBase64Url = (value: string) => {
  const padded = value.replace(/-/g, "+").replace(/_/g, "/");
  const binary = atob(padded + "=".repeat((4 - (padded.length % 4)) % 4));
  return Uint8Array.from(binary, (c) => c.charCodeAt(0));
};

const decodeJson = (value: string) =>
  JSON.parse(new TextDecoder().decode(decodeBase64Url(value)));

const loadJwks = async (env: Env) => {
  if (jwks && Date.now() - jwks.at < 60 * 60 * 1000) return jwks.keys;
  const response = await fetch(`${env.SUPABASE_URL}/auth/v1/.well-known/jwks.json`);
  if (!response.ok) throw new Error("jwks unavailable");
  const body = (await response.json()) as { keys: Jwk[] };
  jwks = { at: Date.now(), keys: body.keys ?? [] };
  return jwks.keys;
};

const verifyToken = async (token: string, env: Env): Promise<AuthUser | null> => {
  try {
    const [rawHeader, rawPayload, rawSignature] = token.split(".");
    if (!rawHeader || !rawPayload || !rawSignature) return null;
    const header = decodeJson(rawHeader) as { alg?: string; kid?: string };
    const payload = decodeJson(rawPayload) as {
      sub?: string;
      exp?: number;
      iss?: string;
      aud?: string | string[];
      user_metadata?: { username?: string };
      email?: string;
    };
    if (header.alg !== "ES256" || !header.kid || !payload.sub) return null;
    if (!payload.exp || payload.exp < now()) return null;
    if (payload.iss !== `${env.SUPABASE_URL}/auth/v1`) return null;
    const audience = Array.isArray(payload.aud) ? payload.aud : [payload.aud];
    if (!audience.includes("authenticated")) return null;

    const key = (await loadJwks(env)).find((candidate) => candidate.kid === header.kid);
    if (!key) return null;
    const imported = await crypto.subtle.importKey(
      "jwk",
      key as unknown as JsonWebKey,
      { name: "ECDSA", namedCurve: "P-256" },
      false,
      ["verify"],
    );
    const valid = await crypto.subtle.verify(
      { name: "ECDSA", hash: "SHA-256" },
      imported,
      decodeBase64Url(rawSignature),
      new TextEncoder().encode(`${rawHeader}.${rawPayload}`),
    );
    if (!valid) return null;

    const username =
      text(payload.user_metadata?.username, 40) ||
      text(payload.email?.split("@")[0], 40) ||
      `user_${payload.sub.slice(0, 8)}`;
    return { id: payload.sub, username: username.toLowerCase() };
  } catch {
    return null;
  }
};

const authUser = async (request: Request, env: Env) => {
  const header = request.headers.get("authorization");
  if (!header?.toLowerCase().startsWith("bearer ")) return null;
  return verifyToken(header.slice(7).trim(), env);
};

const cors = (request: Request, env: Env) => {
  const origin = request.headers.get("origin") ?? "";
  const allowed = env.ALLOWED_ORIGINS.split(",").map((value) => value.trim());
  const selected = allowed.includes(origin) ? origin : allowed[0] ?? "*";
  return {
    "access-control-allow-origin": selected,
    "access-control-allow-headers": "authorization, content-type",
    "access-control-allow-methods": "GET, POST, DELETE, OPTIONS",
    "access-control-max-age": "86400",
    vary: "origin",
  };
};

const withCors = (response: Response, request: Request, env: Env) => {
  const headers = new Headers(response.headers);
  for (const [key, value] of Object.entries(cors(request, env))) {
    headers.set(key, value);
  }
  return new Response(response.body, { status: response.status, headers });
};

const postRow = async (env: Env, id: string, userId: string | null) =>
  env.DB.prepare(
    `select p.*, coalesce(v.value, 0) as user_vote
       from posts p
       left join votes v on v.target_type = 'post' and v.target_id = p.id and v.user_id = ?1
      where p.id = ?2 and p.deleted_at is null`,
  )
    .bind(userId ?? "", id)
    .first();

const listPosts = async (request: Request, env: Env, user: AuthUser | null) => {
  const url = new URL(request.url);
  const sort = url.searchParams.get("sort") === "top" ? "top" : "new";
  const limit = Math.min(Math.max(Number(url.searchParams.get("limit")) || PAGE, 1), 50);
  const before = Number(url.searchParams.get("before")) || 0;

  const order = sort === "top" ? "p.score desc, p.created_at desc" : "p.created_at desc, p.id desc";
  const filter = sort === "new" && before > 0 ? "and p.created_at < ?3" : "";
  const statement = env.DB.prepare(
    `select p.*, coalesce(v.value, 0) as user_vote
       from posts p
       left join votes v on v.target_type = 'post' and v.target_id = p.id and v.user_id = ?1
      where p.deleted_at is null ${filter}
      order by ${order}
      limit ?2`,
  );
  const bound = sort === "new" && before > 0
    ? statement.bind(user?.id ?? "", limit, before)
    : statement.bind(user?.id ?? "", limit);
  const { results } = await bound.all();
  const rows = results ?? [];
  const last = rows.at(-1) as { created_at?: number } | undefined;
  return json({
    posts: rows,
    nextCursor: rows.length === limit ? last?.created_at ?? null : null,
  });
};

const createPost = async (request: Request, env: Env, user: AuthUser) => {
  const body = (await request.json().catch(() => null)) as Record<string, unknown> | null;
  const title = text(body?.title, MAX_TITLE);
  const content = text(body?.body, MAX_BODY);
  if (title.length < 3) return json({ error: "title_too_short" }, 400);
  if (!content) return json({ error: "body_required" }, 400);

  const recent = await env.DB.prepare(
    "select count(*) as count from posts where author_id = ?1 and created_at > ?2",
  )
    .bind(user.id, now() - 600)
    .first<{ count: number }>();
  if ((recent?.count ?? 0) >= 5) return json({ error: "rate_limited" }, 429);

  const id = crypto.randomUUID();
  const at = now();
  await env.DB.prepare(
    `insert into posts (id, author_id, author_username, title, body, game_shop, game_object_id, game_title, created_at, updated_at)
     values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)`,
  )
    .bind(
      id,
      user.id,
      user.username,
      title,
      content,
      text(body?.gameShop, 40) || null,
      text(body?.gameObjectId, 80) || null,
      text(body?.gameTitle, 160) || null,
      at,
    )
    .run();
  return json(await postRow(env, id, user.id), 201);
};

const getPost = async (env: Env, id: string, user: AuthUser | null) => {
  const post = await postRow(env, id, user?.id ?? null);
  if (!post) return json({ error: "not_found" }, 404);
  const { results } = await env.DB.prepare(
    `select c.*, coalesce(v.value, 0) as user_vote
       from comments c
       left join votes v on v.target_type = 'comment' and v.target_id = c.id and v.user_id = ?1
      where c.post_id = ?2 and c.deleted_at is null
      order by c.created_at asc
      limit 300`,
  )
    .bind(user?.id ?? "", id)
    .all();
  return json({ post, comments: results ?? [] });
};

const createComment = async (request: Request, env: Env, user: AuthUser, postId: string) => {
  const body = (await request.json().catch(() => null)) as Record<string, unknown> | null;
  const content = text(body?.body, MAX_COMMENT);
  if (!content) return json({ error: "body_required" }, 400);
  const parentId = text(body?.parentId, 80) || null;
  const post = await postRow(env, postId, user.id);
  if (!post) return json({ error: "not_found" }, 404);
  if (parentId) {
    const parent = await env.DB.prepare(
      "select id from comments where id = ?1 and post_id = ?2 and deleted_at is null",
    )
      .bind(parentId, postId)
      .first();
    if (!parent) return json({ error: "invalid_parent" }, 400);
  }
  const recent = await env.DB.prepare(
    "select count(*) as count from comments where author_id = ?1 and created_at > ?2",
  )
    .bind(user.id, now() - 600)
    .first<{ count: number }>();
  if ((recent?.count ?? 0) >= 20) return json({ error: "rate_limited" }, 429);

  const id = crypto.randomUUID();
  const at = now();
  await env.DB.batch([
    env.DB.prepare(
      `insert into comments (id, post_id, parent_id, author_id, author_username, body, created_at)
       values (?1, ?2, ?3, ?4, ?5, ?6, ?7)`,
    ).bind(id, postId, parentId, user.id, user.username, content, at),
    env.DB.prepare("update posts set comment_count = comment_count + 1 where id = ?1").bind(postId),
  ]);
  const comment = await env.DB.prepare("select * from comments where id = ?1").bind(id).first();
  return json(comment, 201);
};

const vote = async (request: Request, env: Env, user: AuthUser, kind: "post" | "comment", id: string) => {
  const body = (await request.json().catch(() => null)) as { value?: unknown } | null;
  const value = Number(body?.value);
  if (![1, -1, 0].includes(value)) return json({ error: "invalid_vote" }, 400);

  const table = kind === "post" ? "posts" : "comments";
  const target = await env.DB.prepare(`select id from ${table} where id = ?1 and deleted_at is null`)
    .bind(id)
    .first();
  if (!target) return json({ error: "not_found" }, 404);

  const old = await env.DB.prepare(
    "select value from votes where user_id = ?1 and target_type = ?2 and target_id = ?3",
  )
    .bind(user.id, kind, id)
    .first<{ value: number }>();
  const oldValue = old?.value ?? 0;
  const delta = value - oldValue;
  const statements = [];
  if (value === 0) {
    statements.push(
      env.DB.prepare("delete from votes where user_id = ?1 and target_type = ?2 and target_id = ?3")
        .bind(user.id, kind, id),
    );
  } else {
    statements.push(
      env.DB.prepare(
        `insert into votes (user_id, target_type, target_id, value, created_at)
         values (?1, ?2, ?3, ?4, ?5)
         on conflict (user_id, target_type, target_id) do update set value = excluded.value`,
      ).bind(user.id, kind, id, value, now()),
    );
  }
  if (delta !== 0) {
    statements.push(
      env.DB.prepare(`update ${table} set score = score + ?1 where id = ?2`).bind(delta, id),
    );
  }
  await env.DB.batch(statements);
  const updated = await env.DB.prepare(`select score from ${table} where id = ?1`).bind(id).first<{ score: number }>();
  return json({ score: updated?.score ?? 0, userVote: value });
};

const deletePost = async (env: Env, user: AuthUser, id: string) => {
  const post = await env.DB.prepare("select author_id from posts where id = ?1 and deleted_at is null")
    .bind(id)
    .first<{ author_id: string }>();
  if (!post) return json({ error: "not_found" }, 404);
  if (post.author_id !== user.id) return json({ error: "forbidden" }, 403);
  await env.DB.prepare("update posts set deleted_at = ?1 where id = ?2").bind(now(), id).run();
  return json({ ok: true });
};

const report = async (request: Request, env: Env, user: AuthUser) => {
  const body = (await request.json().catch(() => null)) as Record<string, unknown> | null;
  const targetType = text(body?.targetType, 10);
  const targetId = text(body?.targetId, 80);
  const reason = text(body?.reason, 500);
  if (!["post", "comment"].includes(targetType) || !targetId || !reason) {
    return json({ error: "invalid_report" }, 400);
  }
  await env.DB.prepare(
    "insert into reports (id, reporter_id, target_type, target_id, reason, created_at) values (?1, ?2, ?3, ?4, ?5, ?6)",
  )
    .bind(crypto.randomUUID(), user.id, targetType, targetId, reason, now())
    .run();
  return json({ ok: true }, 201);
};

const handle = async (request: Request, env: Env): Promise<Response> => {
  const url = new URL(request.url);
  const path = url.pathname.replace(/\/+$/, "") || "/";
  if (path === "/health") return json({ ok: true, service: "helix-community" });
  if (path === "/posts" && request.method === "GET") return listPosts(request, env, await authUser(request, env));
  if (path === "/posts" && request.method === "POST") {
    const user = await authUser(request, env);
    if (!user) return json({ error: "unauthorized" }, 401);
    return createPost(request, env, user);
  }
  const postMatch = path.match(/^\/posts\/([0-9a-f-]+)$/);
  if (postMatch && request.method === "GET") return getPost(env, postMatch[1], await authUser(request, env));
  if (postMatch && request.method === "DELETE") {
    const user = await authUser(request, env);
    if (!user) return json({ error: "unauthorized" }, 401);
    return deletePost(env, user, postMatch[1]);
  }
  const commentMatch = path.match(/^\/posts\/([0-9a-f-]+)\/comments$/);
  if (commentMatch && request.method === "POST") {
    const user = await authUser(request, env);
    if (!user) return json({ error: "unauthorized" }, 401);
    return createComment(request, env, user, commentMatch[1]);
  }
  const postVote = path.match(/^\/posts\/([0-9a-f-]+)\/vote$/);
  if (postVote && request.method === "POST") {
    const user = await authUser(request, env);
    if (!user) return json({ error: "unauthorized" }, 401);
    return vote(request, env, user, "post", postVote[1]);
  }
  const commentVote = path.match(/^\/comments\/([0-9a-f-]+)\/vote$/);
  if (commentVote && request.method === "POST") {
    const user = await authUser(request, env);
    if (!user) return json({ error: "unauthorized" }, 401);
    return vote(request, env, user, "comment", commentVote[1]);
  }
  if (path === "/reports" && request.method === "POST") {
    const user = await authUser(request, env);
    if (!user) return json({ error: "unauthorized" }, 401);
    return report(request, env, user);
  }
  return json({ error: "not_found" }, 404);
};

export default {
  async fetch(request, env): Promise<Response> {
    if (request.method === "OPTIONS") return new Response(null, { status: 204, headers: cors(request, env) });
    try {
      return withCors(await handle(request, env), request, env);
    } catch (error) {
      console.error("community error", error);
      return withCors(json({ error: "internal" }, 500), request, env);
    }
  },
} satisfies ExportedHandler<Env>;
