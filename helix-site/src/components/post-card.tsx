import { Link } from "react-router";
import type { Post } from "../lib/api";
import { timeAgo, Vote } from "./vote";

export function PostCard({
  post,
  onVote,
}: Readonly<{ post: Post; onVote: (value: number) => void }>) {
  return (
    <article className="post-card">
      <Vote score={post.score} value={post.user_vote} onVote={onVote} />
      <div>
        <Link to={`/community/${post.id}`}>
          <h2 className="post-card__title">{post.title}</h2>
        </Link>
        <div className="post-card__meta">
          <span>@{post.author_username}</span>
          <span>·</span>
          <span>{timeAgo(post.created_at)}</span>
          <span>·</span>
          <span>{post.comment_count} comments</span>
          {post.game_title && <span className="post-card__tag">{post.game_title}</span>}
        </div>
        <p className="post-card__body">{post.body}</p>
      </div>
    </article>
  );
}
