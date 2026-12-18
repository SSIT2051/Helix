import { createClient } from "@supabase/supabase-js";

export const SUPABASE_URL =
  import.meta.env.VITE_SUPABASE_URL ||
  "https://juqofhvnnzhlewlhlkon.supabase.co";

// The publishable/anon key is public by design; row-level security is what
// protects the data. A fork can point this at its own Supabase project.
export const SUPABASE_ANON_KEY =
  import.meta.env.VITE_SUPABASE_ANON_KEY ||
  "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJzdXBhYmFzZSIsInJlZiI6Imp1cW9maHZubnpobGV3bGhsa29uIiwicm9sZSI6ImFub24iLCJpYXQiOjE3OTc2MDk3NjIsImV4cCI6MjExMzE4NTc2Mn0.6AYBXgDOUarUdFF0_oPH81hpEfseqKhJlDFft3l6K9k";

export const supabase = createClient(SUPABASE_URL, SUPABASE_ANON_KEY, {
  auth: {
    persistSession: true,
    autoRefreshToken: true,
    detectSessionInUrl: true,
  },
});
