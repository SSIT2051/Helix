import { Link, NavLink, useParams } from "react-router";

interface Section {
  heading: string;
  body?: string;
  bullets?: string[];
  code?: string;
}

interface Article {
  slug: string;
  title: string;
  summary: string;
  sections: Section[];
}

const articles: Article[] = [
  {
    slug: "getting-started",
    title: "Getting started",
    summary: "Install Helix, open it in local mode, and add an account only when you want one.",
    sections: [
      {
        heading: "Install",
        body: "Download the latest release for your platform. Helix keeps its library, downloads and settings on your machine. No account is required to launch the app.",
        bullets: [
          "Windows and Linux builds are published on the releases page.",
          "The first run creates a local database and asks where your library lives.",
          "Use Settings to point Helix at an existing Hydra library folder if you are migrating.",
        ],
      },
      {
        heading: "Local mode",
        body: "Local mode is the default. It has no cloud dependency: the catalogue, downloads, game pages and cloud-save folder provider all work offline.",
      },
      {
        heading: "Optional account",
        body: "Create a Helix account when you want the community forum, leaderboards or Helix Cloud saves. Email is optional; the account is a username and password.",
      },
    ],
  },
  {
    slug: "sources",
    title: "Download sources",
    summary: "Hydra and Yamata feeds in one library that refreshes every two days.",
    sections: [
      {
        heading: "United library",
        body: "The launcher and the docs site share one catalogue built from the Hydra community feeds and the Yamata Launcher index. The merger deduplicates by feed URL, merges origins and tags, and runs every two days in GitHub Actions. Hydra feeds use Yamata's mirror when the original host is blocked.",
      },
      {
        heading: "Browse and add",
        body: "The launcher lists the catalogue A-Z with collections, reviews and one-click Add to Helix. The docs site has the same list with search and origin filters. Adding your own feed still works from Settings, Download sources, Add source.",
      },
      {
        heading: "Your own site",
        body: "Open Settings, Download sources, Add source, and paste a URL you own or have permission to use. Helix runs the crawler inside the launcher, so you do not need a custom JSON feed or a third-party index. It follows the site's listing pages, finds game links and stores the result locally. A site can also publish a feed at /.well-known/helix-source.json, advertise it with <link rel=\"helix-source\">, or embed it in a <script id=\"helix-source\" type=\"application/json\"> tag. Respect the site's robots.txt and terms.",
      },
      {
        heading: "Source JSON",
        body: "A source feed is a JSON object with a name and a games array. Each game needs a title, an object id, and at least one download option with a URI.",
        code: `{
  "name": "My source",
  "games": [
    {
      "title": "Example game",
      "objectId": "example-game",
      "downloads": [
        { "name": "direct", "uri": "https://example.com/game.zip" }
      ]
    }
  ]
}`,
      },
    ],
  },
  {
    slug: "cloud-saves",
    title: "Cloud saves",
    summary: "Keep saves in a folder, on WebDAV, or in Helix Cloud. Every provider is optional.",
    sections: [
      {
        heading: "Folder",
        body: "Choose any local or synced folder. This is the simplest provider and works with Syncthing, Nextcloud clients or an external drive.",
      },
      {
        heading: "WebDAV",
        body: "Enter the WebDAV URL and credentials for Nextcloud, ownCloud, Synology or another WebDAV server. Helix stores one private folder per game.",
      },
      {
        heading: "Google Drive, OneDrive, Dropbox",
        body: "Helix signs in with the provider's own OAuth page and talks to its REST API directly. There is no rclone or helper binary. A build can embed OAuth app credentials, or you can paste a client ID on the Cloud Save page.",
      },
      {
        heading: "Helix Cloud",
        body: "Helix Cloud uses Supabase Storage under your Helix account. It is a convenience, not a paywall: the folder, WebDAV and native cloud providers remain free and complete.",
      },
      {
        heading: "No subscription",
        body: "There is no paid tier, no storage quota to buy, and no feature held back from local users. Bring your own backend or run your own Supabase project.",
      },
    ],
  },
  {
    slug: "community",
    title: "Community",
    summary: "The forum lives in the launcher above Downloads and on this site.",
    sections: [
      {
        heading: "Where it is",
        body: "Open Community in the launcher sidebar, directly above Downloads. The same posts, comments and votes appear on the website.",
      },
      {
        heading: "Posting",
        body: "Reading is public. Posting, commenting and voting need a Helix account. Sign in under Settings, Cloud save.",
      },
      {
        heading: "Moderation",
        body: "Posts and comments can be reported. Reports go to the same D1 database the forum uses; moderators can remove content without touching your local library.",
      },
    ],
  },
  {
    slug: "privacy",
    title: "Privacy",
    summary: "What stays local, what an account stores, and what the community API receives.",
    sections: [
      {
        heading: "Local first",
        body: "Your library, downloads, playtime and settings stay in the local database. Helix does not upload them unless you choose Helix Cloud or post them yourself.",
      },
      {
        heading: "Account data",
        body: "A Helix account stores a username and a password hash in Supabase Auth. Email is optional. The session token is sealed in the operating system's key store.",
      },
      {
        heading: "Community data",
        body: "Posts, comments and votes are stored in Cloudflare D1. The Worker verifies Supabase tokens with the project's public JWKS; it does not need a service-role key.",
      },
      {
        heading: "No tracking paywall",
        body: "There is no analytics gate and no requirement to sign in to use the launcher. The website's own analytics are separate from the launcher.",
      },
    ],
  },
  {
    slug: "build",
    title: "Build from source",
    summary: "The launcher is Rust and GPUI; the site is React and Vite; the API is a Cloudflare Worker.",
    sections: [
      {
        heading: "Launcher",
        code: `cargo build --release
cargo test`,
      },
      {
        heading: "Website",
        code: `cd helix-site
npm ci
npm run build`,
      },
      {
        heading: "Community Worker",
        code: `cd workers/helix-community
npx wrangler deploy`,
      },
      {
        heading: "Supabase",
        body: "Apply the SQL in supabase/migrations with the Supabase CLI or the SQL editor. The Worker needs SUPABASE_URL, SUPABASE_ANON_KEY and ALLOWED_ORIGINS.",
      },
    ],
  },
  {
    slug: "faq",
    title: "FAQ",
    summary: "Short answers to the questions that come up most.",
    sections: [
      {
        heading: "Is Helix a Hydra fork?",
        body: "Yes. Helix is a free, open fork of Hydra Launcher. It removes the paid cloud tier and keeps the launcher local-first.",
      },
      {
        heading: "Do I need an account?",
        body: "No. Accounts are optional and only unlock community features, leaderboards and Helix Cloud.",
      },
      {
        heading: "Can I use my own cloud?",
        body: "Yes. Use a folder or WebDAV, or run your own Supabase project and point Helix Cloud at it.",
      },
      {
        heading: "Where do I report a bug?",
        body: "Open an issue on the GitHub repository or post in Community with the Helix version and a short reproduction.",
      },
    ],
  },
];

function ArticleView({ article }: { article: Article }) {
  return (
    <article className="wiki-article panel">
      <p className="muted">{article.summary}</p>
      {article.sections.map((section) => (
        <section key={section.heading} className="wiki-section">
          <h2>{section.heading}</h2>
          {section.body && <p>{section.body}</p>}
          {section.bullets && (
            <ul>
              {section.bullets.map((bullet) => (
                <li key={bullet}>{bullet}</li>
              ))}
            </ul>
          )}
          {section.code && <pre className="wiki-code"><code>{section.code}</code></pre>}
        </section>
      ))}
    </article>
  );
}

export function Wiki() {
  const { slug } = useParams();
  const article = articles.find((item) => item.slug === slug) ?? articles[0];

  return (
    <div className="page wiki">
      <div className="page-head">
        <div>
          <span className="hero__eyebrow">Femdoc Wiki</span>
          <h1>Helix documentation</h1>
          <p className="muted" style={{ margin: "8px 0 0" }}>
            Setup, sources, cloud saves and the community, written for the free build.
          </p>
        </div>
        <Link to="/" className="button button--ghost">
          Back to Helix
        </Link>
      </div>

      <div className="wiki-layout">
        <nav className="wiki-nav panel" aria-label="Wiki pages">
          <div className="wiki-nav__title">Pages</div>
          {articles.map((item) => (
            <NavLink
              key={item.slug}
              to={`/wiki/${item.slug}`}
              className={({ isActive }) =>
                `wiki-nav__link${isActive ? " wiki-nav__link--active" : ""}`
              }
            >
              {item.title}
            </NavLink>
          ))}
        </nav>

        <ArticleView article={article} />
      </div>
    </div>
  );
}
