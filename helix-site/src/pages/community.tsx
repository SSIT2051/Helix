import { useCallback, useEffect, useState } from "react";
import { Link, useNavigate } from "react-router";
import { PostCard } from "../components/post-card";
import { community, type Post } from "../lib/api";
import { useAuth } from "../lib/auth";

export function Community() {
  const { session } = useAuth();
  const navigate = useNavigate();
  const [sort, setSort] = useState<"new" | "top">("new");
  const [posts, setPosts] = useState<Post[]>([]);
  const [cursor, setCursor] = useState<number | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(
    async (reset: boolean) => {
      setLoading(true);
      setError(null);
      try {
        const data = await community.list(
          sort,
          reset ? null : cursor,
          session?.access_token,
        );
        setPosts((current) => (reset ? data.posts : [...current, ...data.posts]));
        setCursor(data.nextCursor);
      } catch (cause) {
        setError(cause instanceof Error ? cause.message : "Could not load posts.");
      } finally {
        setLoading(false);
      }
    },
    [cursor, session?.access_token, sort],
  );

  useEffect(() => {
    void load(true);
    // A new sort or sign-in starts from the first page.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sort, session?.access_token]);

  const vote = async (post: Post, value: number) => {
    if (!session) {
      navigate("/login");
      return;
    }
    const delta = value - post.user_vote;
    setPosts((current) =>
      current.map((item) =>
        item.id === post.id
          ? { ...item, score: item.score + delta, user_vote: value }
          : item,
      ),
    );
    try {
      await community.vote("post", post.id, value, session.access_token);
    } catch {
      void load(true);
    }
  };

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>Community</h1>
          <p className="muted" style={{ margin: "8px 0 0" }}>
            Problems, fixes and thoughts about Helix. Upvote what helps.
          </p>
        </div>
        <Link
          to={session ? "/community/new" : "/login"}
          className="button button--primary"
        >
          {session ? "New post" : "Sign in to post"}
        </Link>
      </div>

      <div className="tabs" role="tablist" aria-label="Sort posts">
        <button
          type="button"
          role="tab"
          aria-selected={sort === "new"}
          className={`tab${sort === "new" ? " tab--active" : ""}`}
          onClick={() => setSort("new")}
        >
          New
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={sort === "top"}
          className={`tab${sort === "top" ? " tab--active" : ""}`}
          onClick={() => setSort("top")}
        >
          Top
        </button>
      </div>

      <div style={{ marginTop: 16 }}>
        {error && <div className="form__error">{error}</div>}
        {loading && posts.length === 0 ? (
          <p className="loading">Loading posts…</p>
        ) : posts.length === 0 ? (
          <div className="empty">
            No posts yet. {session ? "Start the first thread." : "Sign in to start the first thread."}
          </div>
        ) : (
          <div className="post-list">
            {posts.map((post) => (
              <PostCard key={post.id} post={post} onVote={(value) => void vote(post, value)} />
            ))}
          </div>
        )}

        {cursor && (
          <button
            type="button"
            className="button button--ghost"
            style={{ marginTop: 14 }}
            disabled={loading}
            onClick={() => void load(false)}
          >
            {loading ? "Loading…" : "Load more"}
          </button>
        )}
      </div>
    </div>
  );
}
