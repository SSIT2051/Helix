import { useState } from "react";
import { Link, useNavigate } from "react-router";
import { community } from "../lib/api";
import { useAuth } from "../lib/auth";

export function NewPost() {
  const { session } = useAuth();
  const navigate = useNavigate();
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [gameTitle, setGameTitle] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  if (!session) {
    return (
      <div className="page narrow">
        <section className="panel">
          <h1>Sign in to post</h1>
          <p className="muted">
            Reading the community is open. Posting and voting need a free Helix
            account.
          </p>
          <Link to="/login" className="button button--primary">
            Sign in
          </Link>
        </section>
      </div>
    );
  }

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const post = await community.create(
        { title, body, gameTitle: gameTitle || undefined },
        session.access_token,
      );
      navigate(`/community/${post.id}`, { replace: true });
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Could not publish the post.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="page narrow">
      <div className="page-head">
        <div>
          <h1>New post</h1>
          <p className="muted" style={{ margin: "8px 0 0" }}>
            Ask for help, report a launcher problem, or share a fix.
          </p>
        </div>
      </div>

      <form className="panel form" onSubmit={submit}>
        {error && <div className="form__error">{error}</div>}
        <div className="field">
          <label htmlFor="post-title">Title</label>
          <input
            id="post-title"
            value={title}
            onChange={(event) => setTitle(event.target.value)}
            maxLength={120}
            placeholder="What is the problem or idea?"
            required
          />
        </div>
        <div className="field">
          <label htmlFor="post-body">Details</label>
          <textarea
            id="post-body"
            value={body}
            onChange={(event) => setBody(event.target.value)}
            maxLength={10000}
            placeholder="What happened, what you tried, and what you expected."
            required
          />
        </div>
        <div className="field">
          <label htmlFor="post-game">Game (optional)</label>
          <input
            id="post-game"
            value={gameTitle}
            onChange={(event) => setGameTitle(event.target.value)}
            maxLength={160}
            placeholder="e.g. Cyberpunk 2077"
          />
        </div>
        <button type="submit" className="button button--primary" disabled={busy}>
          {busy ? "Publishing…" : "Publish"}
        </button>
      </form>
    </div>
  );
}
