import { Link, NavLink, Outlet, Route, Routes, useLocation } from "react-router";
import { useEffect } from "react";
import { useAuth } from "./lib/auth";
import { Home } from "./pages/home";
import { Login } from "./pages/login";
import { Signup } from "./pages/signup";
import { Community } from "./pages/community";
import { NewPost } from "./pages/new-post";
import { PostDetail } from "./pages/post";
import { Leaderboard } from "./pages/leaderboard";
import { Account } from "./pages/account";
import { Wiki } from "./pages/wiki";

export const WIKI_URL =
  import.meta.env.VITE_WIKI_URL || "https://helix-launcher.pages.dev";
export const DOCS_URL =
  import.meta.env.VITE_DOCS_URL || "https://helix-launcher.pages.dev";
export const DOWNLOAD_URL =
  "https://github.com/SSIT2051/Helix/releases/latest";

const navClass = ({ isActive }: { isActive: boolean }) =>
  `nav-link${isActive ? " nav-link--active" : ""}`;

function ScrollToTop() {
  const location = useLocation();
  useEffect(() => {
    window.scrollTo({ top: 0, behavior: "instant" });
  }, [location.pathname]);
  return null;
}

function Layout() {
  const { profile, loading, signOut } = useAuth();

  return (
    <div className="shell">
      <header className="site-header">
        <div className="site-header__inner">
          <Link to="/" className="brand" aria-label="Helix home">
            <span className="brand__mark" aria-hidden="true">
              H
            </span>
            <span className="brand__name">Helix</span>
          </Link>

          <nav className="site-nav" aria-label="Main navigation">
            <NavLink to="/" end className={navClass}>
              Home
            </NavLink>
            <NavLink to="/community" className={navClass}>
              Community
            </NavLink>
            <NavLink to="/leaderboard" className={navClass}>
              Leaderboard
            </NavLink>
            <NavLink to="/wiki" className={navClass}>
              Wiki
            </NavLink>
            <a href={DOCS_URL} className="nav-link" target="_blank" rel="noreferrer">
              Docs
            </a>
            <a href={DOWNLOAD_URL} className="nav-link" target="_blank" rel="noreferrer">
              Download
            </a>
          </nav>

          <div className="site-header__account">
            {loading ? null : profile ? (
              <>
                <Link to="/account" className="account-chip">
                  <span className="account-chip__avatar">
                    {profile.display_name.slice(0, 1).toUpperCase()}
                  </span>
                  <span>{profile.display_name}</span>
                </Link>
                <button type="button" className="button button--ghost" onClick={() => void signOut()}>
                  Sign out
                </button>
              </>
            ) : (
              <>
                <Link to="/login" className="button button--ghost">
                  Sign in
                </Link>
                <Link to="/signup" className="button button--primary">
                  Create account
                </Link>
              </>
            )}
          </div>
        </div>
      </header>

      <main className="site-main">
        <Outlet />
      </main>

      <footer className="site-footer">
        <div>
          <strong>Helix</strong> — free, open, and yours. No cloud paywall.
        </div>
        <div className="site-footer__links">
          <Link to="/community">Community</Link>
          <Link to="/wiki">Wiki</Link>
          <a href={DOCS_URL} target="_blank" rel="noreferrer">
            Docs
          </a>
          <a href={DOWNLOAD_URL} target="_blank" rel="noreferrer">
            Releases
          </a>
        </div>
      </footer>
    </div>
  );
}

export function App() {
  return (
    <>
      <ScrollToTop />
      <Routes>
        <Route element={<Layout />}>
          <Route path="/" element={<Home />} />
          <Route path="/login" element={<Login />} />
          <Route path="/signup" element={<Signup />} />
          <Route path="/community" element={<Community />} />
          <Route path="/community/new" element={<NewPost />} />
          <Route path="/community/:id" element={<PostDetail />} />
          <Route path="/leaderboard" element={<Leaderboard />} />
          <Route path="/account" element={<Account />} />
          <Route path="/wiki" element={<Wiki />} />
          <Route path="/wiki/:slug" element={<Wiki />} />
          <Route
            path="*"
            element={
              <section className="page narrow">
                <h1>Page not found</h1>
                <p className="muted">That link does not exist in Helix.</p>
                <Link to="/" className="button button--primary">
                  Back home
                </Link>
              </section>
            }
          />
        </Route>
      </Routes>
    </>
  );
}
