import { useEffect, useState } from "react";
import { Link, useNavigate } from "react-router";
import { useAuth } from "../lib/auth";

export function Signup() {
  const { profile, signUp } = useAuth();
  const navigate = useNavigate();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [email, setEmail] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (profile) navigate("/community", { replace: true });
  }, [profile, navigate]);

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    const message = await signUp({ username, password, email });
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
        <h1>Create a Helix account</h1>
        <p className="muted" style={{ marginTop: 8 }}>
          One username and a password. Email is optional and only kept as a
          private contact field; it is never shown publicly.
        </p>

        <form className="form" onSubmit={submit} style={{ marginTop: 22 }}>
          {error && <div className="form__error">{error}</div>}
          <div className="field">
            <label htmlFor="signup-username">Username</label>
            <input
              id="signup-username"
              autoComplete="username"
              autoFocus
              value={username}
              onChange={(event) => setUsername(event.target.value)}
              placeholder="your_username"
              minLength={3}
              maxLength={24}
              pattern="[a-zA-Z0-9_]+"
              required
            />
            <span className="field__hint">3–24 letters, numbers or underscores.</span>
          </div>
          <div className="field">
            <label htmlFor="signup-password">Password</label>
            <input
              id="signup-password"
              type="password"
              autoComplete="new-password"
              value={password}
              onChange={(event) => setPassword(event.target.value)}
              minLength={8}
              required
            />
          </div>
          <div className="field">
            <label htmlFor="signup-email">Email (optional)</label>
            <input
              id="signup-email"
              type="email"
              autoComplete="email"
              value={email}
              onChange={(event) => setEmail(event.target.value)}
              placeholder="you@example.com"
            />
            <span className="field__hint">
              Used only as a private contact field. You sign in with your username.
            </span>
          </div>
          <button className="button button--primary" type="submit" disabled={busy}>
            {busy ? "Creating account…" : "Create account"}
          </button>
        </form>

        <p className="auth-card__switch">
          Already have an account? <Link to="/login">Sign in</Link>
        </p>
      </section>
    </div>
  );
}
