import { useCallback, useEffect, useMemo, useState } from "react";
import { Link, useNavigate, useParams } from "react-router";
import { timeAgo, Vote } from "../components/vote";
import { community, type Comment, type Post } from "../lib/api";
import { useAuth } from "../lib/auth";

function CommentNode({
  comment,
  children,
  onVote,
  onReply,
  depth,
}: Readonly<{
  comment: Comment;
  children: Map<string | null, Comment[]>;
  onVote: (comment: Comment, value: number) => void;
  onReply: (comment: Comment) => void;
  depth: number;
}>) {
  return (
    <div className="comment" style={{ marginLeft: depth > 0 ? 18 : 0 }}>
      <div className="comment__head">
        <span className="comment__author">@{comment.author_username}</span>
        <span>{timeAgo(comment.created_at)}</span>
        <Vote score={comment.score} value={comment.user_vote} onVote={(value) => onVote(comment, value)} compact />
      </div>
      <p className="comment__body">{comment.body}</p>
      <div className="comment__actions">
        <button type="button" className="link-button" onClick={() => onReply(comment)}>
          Reply
        </button>
      </div>
      {(children.get(comment.id) ?? []).map((child) => (
        <CommentNode
          key={child.id}
          comment={child}
          children={children}
          onVote={onVote}
          onReply={onReply}
          depth={depth + 1}
        />
      ))}
    </div>
  );
}

export function PostDetail() {
  const { id } = useParams();
  const { session } = useAuth();
  const navigate = useNavigate();
  const [post, setPost] = useState<Post | null>(null);
  const [comments, setComments] = useState<Comment[]>([]);
  const [body, setBody] = useState("");
  const [replyTo, setReplyTo] = useState<Comment | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    if (!id) return;
    setLoading(true);
    setError(null);
    try {
      const data = await community.get(id, session?.access_token);
      setPost(data.post);
      setComments(data.comments);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Could not load the post.");
    } finally {
      setLoading(false);
    }
  }, [id, session?.access_token]);

  useEffect(() => {
    void load();
  }, [load]);

  const tree = useMemo(() => {
    const map = new Map<string | null, Comment[]>();
    for (const comment of comments) {
      const key = comment.parent_id;
      map.set(key, [...(map.get(key) ?? []), comment]);
    }
    return map;
  }, [comments]);

  const votePost = async (value: number) => {
    if (!post) return;
    if (!session) {
      navigate("/login");
      return;
    }
    const delta = value - post.user_vote;
    setPost({ ...post, score: post.score + delta, user_vote: value });
    try {
      await community.vote("post", post.id, value, session.access_token);
    } catch {
      void load();
    }
  };

  const voteComment = async (comment: Comment, value: number) => {
    if (!session) {
      navigate("/login");
      return;
    }
    const delta = value - comment.user_vote;
    setComments((current) =>
      current.map((item) =>
        item.id === comment.id
          ? { ...item, score: item.score + delta, user_vote: value }
          : item,
      ),
    );
    try {
      await community.vote("comment", comment.id, value, session.access_token);
    } catch {
      void load();
    }
  };

  const submitComment = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!session || !id || !body.trim()) return;
    setBusy(true);
    setError(null);
    try {
      const comment = await community.comment(
        id,
        body,
        session.access_token,
        replyTo?.id,
      );
      setComments((current) => [...current, comment]);
      setBody("");
      setReplyTo(null);
      setPost((current) =>
        current ? { ...current, comment_count: current.comment_count + 1 } : current,
      );
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Could not post the comment.");
    } finally {
      setBusy(false);
    }
  };

  if (loading) return <div className="page narrow"><p className="loading">Loading post…</p></div>;
  if (!post) {
    return (
      <div className="page narrow">
        <div className="empty">{error ?? "Post not found."}</div>
        <Link to="/community" className="button button--ghost" style={{ marginTop: 14 }}>
          Back to community
        </Link>
      </div>
    );
  }

  return (
    <div className="page narrow">
      <Link to="/community" className="link-button">
        ← Back to community
      </Link>
      <article className="panel" style={{ marginTop: 14 }}>
        <div style={{ display: "flex", gap: 14 }}>
          <Vote score={post.score} value={post.user_vote} onVote={(value) => void votePost(value)} />
          <div style={{ minWidth: 0 }}>
            <h1 className="post-detail__title">{post.title}</h1>
            <div className="post-card__meta">
              <span>@{post.author_username}</span>
              <span>·</span>
              <span>{timeAgo(post.created_at)}</span>
              {post.game_title && <span className="post-card__tag">{post.game_title}</span>}
            </div>
            <p className="post-detail__body">{post.body}</p>
          </div>
        </div>
      </article>

      <section style={{ marginTop: 28 }}>
        <h2>{post.comment_count} comments</h2>
        {error && <div className="form__error" style={{ marginTop: 12 }}>{error}</div>}
        <div className="comments">
          {(tree.get(null) ?? []).map((comment) => (
            <CommentNode
              key={comment.id}
              comment={comment}
              children={tree}
              onVote={(item, value) => void voteComment(item, value)}
              onReply={(item) => setReplyTo(item)}
              depth={0}
            />
          ))}
          {comments.length === 0 && <div className="empty">No comments yet.</div>}
        </div>

        {session ? (
          <form className="panel form" onSubmit={submitComment} style={{ marginTop: 18 }}>
            {replyTo && (
              <div className="muted" style={{ fontSize: 13 }}>
                Replying to @{replyTo.author_username}{" "}
                <button type="button" className="link-button" onClick={() => setReplyTo(null)}>
                  cancel
                </button>
              </div>
            )}
            <div className="field">
              <label htmlFor="comment-body">Add a comment</label>
              <textarea
                id="comment-body"
                value={body}
                onChange={(event) => setBody(event.target.value)}
                maxLength={5000}
                placeholder="Be specific. Say what you tried."
                required
              />
            </div>
            <button className="button button--primary" type="submit" disabled={busy}>
              {busy ? "Posting…" : "Post comment"}
            </button>
          </form>
        ) : (
          <div className="panel" style={{ marginTop: 18 }}>
            <p className="muted" style={{ margin: 0 }}>
              <Link to="/login" style={{ color: "var(--accent-strong)", fontWeight: 700 }}>
                Sign in
              </Link>{" "}
              to comment or vote.
            </p>
          </div>
        )}
      </section>
    </div>
  );
}
