import { Link } from "react-router";
import { useAuth } from "../lib/auth";

const hours = (seconds: number) => `${(seconds / 3600).toFixed(1)}h`;

export function Account() {
  const { profile, session, signOut } = useAuth();

  if (!profile) {
    return (
      <div className="page narrow">
        <section className="panel">
          <h1>Account</h1>
          <p className="muted">Sign in to see your Helix profile and playtime.</p>
          <Link to="/login" className="button button--primary">
            Sign in
          </Link>
        </section>
      </div>
    );
  }

  return (
    <div className="page narrow">
      <div className="page-head">
        <div>
          <span className="muted">Signed in as</span>
          <h1>@{profile.username}</h1>
        </div>
        <button type="button" className="button button--ghost" onClick={() => void signOut()}>
          Sign out
        </button>
      </div>

      <section className="panel">
        <h2>{profile.display_name}</h2>
        <p className="muted">
          Member since {new Date(profile.created_at).toLocaleDateString()}. This
          account is optional: it only powers the community, leaderboard and
          Helix Cloud saves.
        </p>

        <div className="account-grid">
          <div className="stat-card">
            <strong>{hours(profile.playtime_seconds)}</strong>
            <span>Total playtime</span>
          </div>
          <div className="stat-card">
            <strong>{profile.games_played}</strong>
            <span>Games recorded</span>
          </div>
          <div className="stat-card">
            <strong>{session ? "Active" : "—"}</strong>
            <span>Session</span>
          </div>
        </div>
      </section>

      <section className="panel" style={{ marginTop: 14 }}>
        <h2>Privacy</h2>
        <p className="muted" style={{ marginBottom: 0 }}>
          Your username and playtime totals are public on the leaderboard. Your
          optional email is private and never shown in the community. Signing out
          stops playtime uploads until you sign in again.
        </p>
      </section>
    </div>
  );
}
