import { useEffect, useState } from "react";
import { Link, useNavigate } from "react-router";
import { useAuth } from "../lib/auth";

export function Login() {
  const { profile, signIn } = useAuth();
  const navigate = useNavigate();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (profile) navigate("/community", { replace: true });
  }, [profile, navigate]);

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    const message = await signIn(username, password);
    setBusy(false);
    if (message) {
      setError(message);
      return;
    }
    navigate("/community", { replace: true });
  };

  return (
    <div className="auth-page">
      <section className="panel auth-card">
        <h1>Welcome back</h1>
        <p className="muted" style={{ marginTop: 8 }}>
          Sign in to post in the community and appear on the leaderboard. The
          launcher itself never requires an account.
        </p>

        <form className="form" onSubmit={submit} style={{ marginTop: 22 }}>
          {error && <div className="form__error">{error}</div>}
          <div className="field">
            <label htmlFor="login-username">Username</label>
            <input
              id="login-username"
              autoComplete="username"
              autoFocus
              value={username}
              onChange={(event) => setUsername(event.target.value)}
              placeholder="your_username"
              required
            />
          </div>
          <div className="field">
            <label htmlFor="login-password">Password</label>
            <input
              id="login-password"
              type="password"
              autoComplete="current-password"
              value={password}
              onChange={(event) => setPassword(event.target.value)}
              required
            />
          </div>
          <button className="button button--primary" type="submit" disabled={busy}>
            {busy ? "Signing in…" : "Sign in"}
          </button>
        </form>

        <p className="auth-card__switch">
          New here? <Link to="/signup">Create a free account</Link>
        </p>
      </section>
    </div>
  );
}
