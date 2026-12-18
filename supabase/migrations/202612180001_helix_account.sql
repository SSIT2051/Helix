-- Helix accounts, public profiles, playtime leaderboard, and cloud-save storage.
-- The project is dedicated to Helix; the web and desktop clients use the anon key.

create table if not exists public.profiles (
  id uuid primary key references auth.users (id) on delete cascade,
  username text not null unique check (username = lower(username)),
  display_name text,
  avatar_url text,
  contact_email text,
  email_optional boolean not null default true,
  playtime_seconds bigint not null default 0,
  games_played integer not null default 0,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);

alter table public.profiles enable row level security;

drop policy if exists "read own profile" on public.profiles;
create policy "read own profile"
  on public.profiles for select
  using (auth.uid() = id);

drop policy if exists "update own profile" on public.profiles;
create policy "update own profile"
  on public.profiles for update
  using (auth.uid() = id)
  with check (auth.uid() = id);

-- Safe columns only: contact_email stays private.
create or replace view public.public_profiles
with (security_invoker = false)
as
select
  id,
  username,
  coalesce(display_name, username) as display_name,
  avatar_url,
  playtime_seconds,
  games_played,
  created_at
from public.profiles;

grant select on public.public_profiles to anon, authenticated;

create or replace function public.handle_new_helix_user()
returns trigger
language plpgsql
security definer
set search_path = public
as $$
declare
  uname text;
begin
  uname := lower(coalesce(new.raw_user_meta_data ->> 'username', 'user_' || substr(new.id::text, 1, 8)));
  insert into public.profiles (id, username, display_name, contact_email, email_optional)
  values (
    new.id,
    uname,
    coalesce(nullif(new.raw_user_meta_data ->> 'display_name', ''), uname),
    nullif(new.raw_user_meta_data ->> 'contact_email', ''),
    coalesce((new.raw_user_meta_data ->> 'email_optional')::boolean, true)
  );
  return new;
end;
$$;

drop trigger if exists on_auth_user_created_helix on auth.users;
create trigger on_auth_user_created_helix
  after insert on auth.users
  for each row execute function public.handle_new_helix_user();

create table if not exists public.user_game_playtime (
  user_id uuid not null references auth.users (id) on delete cascade,
  shop text not null,
  object_id text not null,
  title text,
  seconds bigint not null default 0 check (seconds >= 0),
  last_played_at timestamptz not null default now(),
  primary key (user_id, shop, object_id)
);

create index if not exists user_game_playtime_user_recent
  on public.user_game_playtime (user_id, last_played_at desc);

alter table public.user_game_playtime enable row level security;

drop policy if exists "read own playtime" on public.user_game_playtime;
create policy "read own playtime"
  on public.user_game_playtime for select
  using (auth.uid() = user_id);

create index if not exists profiles_playtime_rank
  on public.profiles (playtime_seconds desc, games_played desc, created_at asc);

create or replace function public.record_playtime(
  p_shop text,
  p_object_id text,
  p_title text,
  p_seconds integer
)
returns bigint
language plpgsql
security definer
set search_path = public
as $$
declare
  uid uuid := auth.uid();
  total bigint;
begin
  if uid is null then
    raise exception 'not authenticated';
  end if;
  if p_shop is null or p_object_id is null or length(p_shop) = 0 or length(p_object_id) = 0 then
    raise exception 'invalid game';
  end if;
  if p_seconds is null or p_seconds <= 0 or p_seconds > 86400 then
    raise exception 'invalid seconds';
  end if;

  insert into public.user_game_playtime (user_id, shop, object_id, title, seconds, last_played_at)
  values (uid, p_shop, p_object_id, nullif(p_title, ''), p_seconds, now())
  on conflict (user_id, shop, object_id) do update
    set seconds = public.user_game_playtime.seconds + excluded.seconds,
        title = coalesce(excluded.title, public.user_game_playtime.title),
        last_played_at = now();

  update public.profiles p
  set playtime_seconds = (
        select coalesce(sum(seconds), 0) from public.user_game_playtime where user_id = uid
      ),
      games_played = (
        select count(*) from public.user_game_playtime where user_id = uid
      ),
      updated_at = now()
  where p.id = uid
  returning playtime_seconds into total;

  return total;
end;
$$;

grant execute on function public.record_playtime(text, text, text, integer) to authenticated;

insert into storage.buckets (id, name, public, file_size_limit)
values ('helix-cloud-saves', 'helix-cloud-saves', false, 2147483648)
on conflict (id) do nothing;

drop policy if exists "helix saves are per user" on storage.objects;
create policy "helix saves are per user"
  on storage.objects for all
  to authenticated
  using (
    bucket_id = 'helix-cloud-saves'
    and (storage.foldername(name))[1] = auth.uid()::text
  )
  with check (
    bucket_id = 'helix-cloud-saves'
    and (storage.foldername(name))[1] = auth.uid()::text
  );
