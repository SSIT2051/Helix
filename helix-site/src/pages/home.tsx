import { Link } from "react-router";
import { DOWNLOAD_URL } from "../app";
import { useAuth } from "../lib/auth";

const features = [
  {
    icon: "↺",
    title: "Free cloud saves",
    body: "Save to your own WebDAV server, a folder, or Helix Cloud. No subscription and no Helix-hosted paywall.",
  },
  {
    icon: "◎",
    title: "Optional account",
    body: "Use Helix without an account. Sign in only when you want leaderboards, community posts or cloud saves.",
  },
  {
    icon: "✦",
    title: "Open community",
    body: "Post problems and thoughts, comment, and vote. The community is for Helix itself, not a general forum.",
  },
  {
    icon: "⌁",
    title: "Every source",
    body: "Point Helix at an ordinary site URL you have permission to use and index its games directly.",
  },
  {
    icon: "▤",
    title: "Local first",
    body: "Downloads, installs and library data stay on your machine. Cloud is an option, never a requirement.",
  },
  {
    icon: "◇",
    title: "Open source",
    body: "The launcher, the community API and this site are open. Fork them, audit them, or run your own.",
  },
];

export function Home() {
  const { profile } = useAuth();

  return (
    <div className="page">
      <section className="hero">
        <div>
          <span className="hero__eyebrow">Helix 5 · free and open</span>
          <h1>
            Your games.
            <br />
            <span>Your cloud. Your rules.</span>
          </h1>
          <p className="hero__lead">
            Helix is a free game launcher with no Hydra Cloud paywall. Keep your
            library local, connect the save backend you already own, and join a
            small community built around the launcher itself.
          </p>
          <div className="hero__actions">
            <a href={DOWNLOAD_URL} className="button button--primary" target="_blank" rel="noreferrer">
              Download Helix
            </a>
            <Link to={profile ? "/community" : "/signup"} className="button button--ghost">
              {profile ? "Open community" : "Create a free account"}
            </Link>
            <Link to="/wiki" className="button button--ghost">
              Read the wiki
            </Link>
          </div>
          <div className="install-command" aria-label="Linux install command">
            <span>Linux, one command. No GitHub login and no build.</span>
            <code>curl -fsSL https://raw.githubusercontent.com/SSIT2051/Helix/main/install.sh | sh</code>
          </div>
        </div>

        <aside className="hero__card" aria-label="Helix account status">
          <div className="hero__card-label">Account is optional</div>
          <div className="hero__stat">
            <strong>{profile ? `@${profile.username}` : "Local mode"}</strong>
            <span>{profile ? "signed in" : "no account needed"}</span>
          </div>
          <div className="hero__row">
            <span className="dot" />
            Library and downloads work offline
          </div>
          <div className="hero__row">
            <span className="dot" />
            Cloud saves use your own backend
          </div>
          <div className="hero__row">
            <span className="dot" />
            Community and leaderboard need an account
          </div>
        </aside>
      </section>

      <div className="section-head">
        <div>
          <h2>Built around the launcher</h2>
          <p className="muted" style={{ margin: "6px 0 0" }}>
            The parts Hydra put behind a subscription are free here.
          </p>
        </div>
      </div>

      <section className="feature-grid">
        {features.map((feature) => (
          <article className="feature" key={feature.title}>
            <span className="feature__icon" aria-hidden="true">
              {feature.icon}
            </span>
            <h3>{feature.title}</h3>
            <p>{feature.body}</p>
          </article>
        ))}
      </section>
    </div>
  );
}
