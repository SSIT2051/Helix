import { useEffect, useState } from "react";
import { supabase } from "../lib/supabase";
import type { Profile } from "../lib/auth";

const hours = (seconds: number) => {
  if (seconds < 3600) return `${Math.round(seconds / 60)}m`;
  return `${(seconds / 3600).toFixed(1)}h`;
};

export function Leaderboard() {
  const [profiles, setProfiles] = useState<Profile[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    supabase
      .from("public_profiles")
      .select("id, username, display_name, avatar_url, playtime_seconds, games_played, created_at")
      .order("playtime_seconds", { ascending: false })
      .order("games_played", { ascending: false })
      .limit(50)
      .then(({ data, error: cause }) => {
        if (cause) setError(cause.message);
        setProfiles((data as Profile[] | null) ?? []);
        setLoading(false);
      });
  }, []);

  return (
    <div className="page narrow">
      <div className="page-head">
        <div>
          <h1>Leaderboard</h1>
          <p className="muted" style={{ margin: "8px 0 0" }}>
            Total playtime recorded by signed-in Helix launchers. Nothing is
            tracked unless you sign in and record playtime.
          </p>
        </div>
      </div>

      {loading && <p className="loading">Loading leaderboard…</p>}
      {error && <div className="form__error">{error}</div>}
      {!loading && profiles.length === 0 && (
        <div className="empty">No playtime recorded yet. Be the first.</div>
      )}

      <div className="leaderboard">
        {profiles.map((profile, index) => (
          <div className="leaderboard__row" key={profile.id}>
            <span className="leaderboard__rank">#{index + 1}</span>
            <span className="leaderboard__name">
              @{profile.username}
              <span className="muted" style={{ fontWeight: 500 }}>
                {" "}
                · {profile.display_name}
              </span>
            </span>
            <span className="leaderboard__stat">{hours(profile.playtime_seconds)}</span>
            <span className="leaderboard__stat leaderboard__stat--games">
              {profile.games_played} games
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}
