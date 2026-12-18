-- Helix community: Reddit-like posts, comments and votes. Auth lives in Supabase.
create table if not exists posts (
  id text primary key,
  author_id text not null,
  author_username text not null,
  title text not null,
  body text not null,
  game_shop text,
  game_object_id text,
  game_title text,
  score integer not null default 0,
  comment_count integer not null default 0,
  created_at integer not null,
  updated_at integer not null,
  deleted_at integer
);

create index if not exists posts_new on posts (deleted_at, created_at desc, id desc);
create index if not exists posts_top on posts (deleted_at, score desc, created_at desc);
create index if not exists posts_author on posts (author_id, created_at desc);

create table if not exists comments (
  id text primary key,
  post_id text not null references posts (id) on delete cascade,
  parent_id text references comments (id) on delete cascade,
  author_id text not null,
  author_username text not null,
  body text not null,
  score integer not null default 0,
  created_at integer not null,
  deleted_at integer
);

create index if not exists comments_post on comments (post_id, created_at asc);
create index if not exists comments_parent on comments (parent_id, created_at asc);

create table if not exists votes (
  user_id text not null,
  target_type text not null check (target_type in ('post', 'comment')),
  target_id text not null,
  value integer not null check (value in (-1, 1)),
  created_at integer not null,
  primary key (user_id, target_type, target_id)
);

create index if not exists votes_target on votes (target_type, target_id);

create table if not exists reports (
  id text primary key,
  reporter_id text not null,
  target_type text not null,
  target_id text not null,
  reason text not null,
  created_at integer not null,
  resolved_at integer
);

create index if not exists reports_open on reports (resolved_at, created_at desc);
