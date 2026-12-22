import type { Session } from "@supabase/supabase-js";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { supabase } from "./supabase";

export interface Profile {
  id: string;
  username: string;
  display_name: string;
  avatar_url: string | null;
  playtime_seconds: number;
  games_played: number;
  created_at: string;
}

interface AuthValue {
  session: Session | null;
  profile: Profile | null;
  loading: boolean;
  signIn: (username: string, password: string) => Promise<string | null>;
  signUp: (input: {
    username: string;
    password: string;
    email?: string;
  }) => Promise<string | null>;
  signOut: () => Promise<void>;
  refreshProfile: () => Promise<void>;
}

const AuthContext = createContext<AuthValue | null>(null);

const authEmail = (username: string) => `${username.trim().toLowerCase()}@helix.local`;

/// The site was opened from the launcher's "Login with Helix" button.
export const desktopMode = () =>
  new URLSearchParams(window.location.search).get("desktop") === "1";

/// `hydralauncher://helix-auth?...`, handled by the launcher's deep-link
/// handler. The launcher checks the token with Supabase before storing it.
export const launcherDeepLink = (session: Session) => {
  const params = new URLSearchParams({
    access_token: session.access_token,
    refresh_token: session.refresh_token,
    expires_at: String(session.expires_at ?? 0),
  });
  return `hydralauncher://helix-auth?${params.toString()}`;
};

const loadProfile = async (session: Session | null) => {
  if (!session) return null;
  const { data } = await supabase
    .from("public_profiles")
    .select("*")
    .eq("id", session.user.id)
    .maybeSingle();
  return (data as Profile | null) ?? null;
};

export function AuthProvider({ children }: Readonly<{ children: ReactNode }>) {
  const [session, setSession] = useState<Session | null>(null);
  const [profile, setProfile] = useState<Profile | null>(null);
  const [loading, setLoading] = useState(true);

  const refreshProfile = useCallback(async () => {
    setProfile(await loadProfile(session));
  }, [session]);

  useEffect(() => {
    let active = true;
    supabase.auth.getSession().then(async ({ data }) => {
      if (!active) return;
      setSession(data.session);
      setProfile(await loadProfile(data.session));
      setLoading(false);
    });
    const { data } = supabase.auth.onAuthStateChange((_event, next) => {
      if (!active) return;
      setSession(next);
      void loadProfile(next).then(setProfile);
    });
    return () => {
      active = false;
      data.subscription.unsubscribe();
    };
  }, []);

  const signIn = useCallback(async (username: string, password: string) => {
    const { error } = await supabase.auth.signInWithPassword({
      email: authEmail(username),
      password,
    });
    return error ? "That username and password did not match." : null;
  }, []);

  const signUp = useCallback(
    async (input: { username: string; password: string; email?: string }) => {
      const username = input.username.trim().toLowerCase();
      if (!/^[a-z0-9_]{3,24}$/.test(username)) {
        return "Use 3-24 letters, numbers or underscores.";
      }
      if (input.password.length < 8) {
        return "Use at least 8 characters for the password.";
      }
      const { data, error } = await supabase.auth.signUp({
        email: authEmail(username),
        password: input.password,
        options: {
          data: {
            username,
            contact_email: input.email?.trim() || null,
            email_optional: !input.email?.trim(),
          },
        },
      });
      if (error) {
        return error.message.toLowerCase().includes("already")
          ? "That username is already taken."
          : "Could not create the account. Try another username.";
      }
      if (!data.session) {
        const signedIn = await supabase.auth.signInWithPassword({
          email: authEmail(username),
          password: input.password,
        });
        if (signedIn.error) return "Account created. Please sign in.";
      }
      return null;
    },
    [],
  );

  const signOut = useCallback(async () => {
    await supabase.auth.signOut();
    setProfile(null);
  }, []);

  const value = useMemo(
    () => ({ session, profile, loading, signIn, signUp, signOut, refreshProfile }),
    [session, profile, loading, signIn, signUp, signOut, refreshProfile],
  );

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth() {
  const value = useContext(AuthContext);
  if (!value) throw new Error("useAuth must be used inside AuthProvider");
  return value;
}
