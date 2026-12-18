export const COMMUNITY_API =
  import.meta.env.VITE_COMMUNITY_API_URL ||
  "https://helix-community-api.pns2051gaimer.workers.dev";

export interface Post {
  id: string;
  author_id: string;
  author_username: string;
  title: string;
  body: string;
  game_shop: string | null;
  game_object_id: string | null;
  game_title: string | null;
  score: number;
  comment_count: number;
  created_at: number;
  updated_at: number;
  user_vote: number;
}

export interface Comment {
  id: string;
  post_id: string;
  parent_id: string | null;
  author_id: string;
  author_username: string;
  body: string;
  score: number;
  created_at: number;
  user_vote: number;
}

const request = async <T>(
  path: string,
  options: { method?: string; body?: unknown; token?: string } = {},
): Promise<T> => {
  const response = await fetch(`${COMMUNITY_API}${path}`, {
    method: options.method ?? "GET",
    headers: {
      "content-type": "application/json",
      ...(options.token ? { authorization: `Bearer ${options.token}` } : {}),
    },
    body: options.body === undefined ? undefined : JSON.stringify(options.body),
  });
  const data = await response.json().catch(() => ({}));
  if (!response.ok) {
    throw new Error(data.error ?? `Request failed (${response.status})`);
  }
  return data as T;
};

export const community = {
  list: (sort: "new" | "top", before?: number | null, token?: string) => {
    const query = new URLSearchParams({ sort, limit: "20" });
    if (before) query.set("before", String(before));
    return request<{ posts: Post[]; nextCursor: number | null }>(
      `/posts?${query}`,
      { token },
    );
  },
  get: (id: string, token?: string) =>
    request<{ post: Post; comments: Comment[] }>(`/posts/${id}`, { token }),
  create: (
    body: { title: string; body: string; gameTitle?: string },
    token: string,
  ) => request<Post>("/posts", { method: "POST", body, token }),
  comment: (id: string, body: string, token: string, parentId?: string) =>
    request<Comment>(`/posts/${id}/comments`, {
      method: "POST",
      body: { body, parentId },
      token,
    }),
  vote: (kind: "post" | "comment", id: string, value: number, token: string) =>
    request<{ score: number; userVote: number }>(
      `/${kind}s/${id}/vote`,
      { method: "POST", body: { value }, token },
    ),
};
