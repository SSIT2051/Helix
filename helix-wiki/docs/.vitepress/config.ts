import { defineConfig } from "vitepress";

export default defineConfig({
  title: "Helix",
  description:
    "The local-first game launcher. Free, open, and yours. No cloud paywall.",
  lang: "en-US",
  cleanUrls: true,
  lastUpdated: true,
  appearance: true,
  sitemap: { hostname: "https://helix-launcher.pages.dev" },
  head: [
    ["meta", { name: "theme-color", content: "#e11d2e" }],
    ["link", { rel: "icon", href: "/icon.png" }],
    ["meta", { property: "og:type", content: "website" }],
    [
      "meta",
      {
        property: "og:title",
        content: "Helix — the local-first game launcher",
      },
    ],
    [
      "meta",
      {
        property: "og:description",
        content:
          "Free, open, and yours. Local library, bring-your-own cloud saves, and an optional community.",
      },
    ],
    [
      "meta",
      {
        property: "og:image",
        content: "https://helix-launcher.pages.dev/og-default.jpg",
      },
    ],
    ["meta", { name: "twitter:card", content: "summary_large_image" }],
  ],
  themeConfig: {
    logo: "/icon.png",
    siteTitle: "Helix",
    nav: [
      { text: "Guide", link: "/guide/getting-started" },
      { text: "Wiki", link: "/wiki/" },
      { text: "Sources", link: "/sources" },
      { text: "Community", link: "https://helix-community.pages.dev/community" },
      {
        text: "Legal",
        items: [
          { text: "Privacy", link: "/privacy" },
          { text: "Terms of service", link: "/terms" },
        ],
      },
      {
        text: "Download",
        link: "https://github.com/SSIT2051/Helix/releases/latest",
      },
    ],
    sidebar: {
      "/guide/": [
        {
          text: "Guide",
          items: [
            { text: "Getting started", link: "/guide/getting-started" },
            { text: "Accounts and profiles", link: "/guide/profiles" },
            { text: "Cloud saves and data", link: "/guide/cloud-saves" },
            { text: "Download sources", link: "/guide/sources" },
            { text: "Customization", link: "/guide/customization" },
          ],
        },
      ],
      "/wiki/": [
        {
          text: "Wiki",
          items: [
            { text: "Overview", link: "/wiki/" },
            { text: "Install", link: "/wiki/install" },
            { text: "Local mode", link: "/wiki/local-mode" },
            { text: "Cloud data", link: "/wiki/cloud-data" },
            { text: "Privacy", link: "/wiki/privacy" },
            { text: "Build from source", link: "/wiki/build" },
          ],
        },
      ],
    },
    socialLinks: [
      { icon: "github", link: "https://github.com/SSIT2051/Helix" },
    ],
    search: { provider: "local" },
    footer: {
      message: "Free, open, and yours. No cloud paywall.",
      copyright: "Helix contributors",
    },
    outline: { level: [2, 3] },
  },
});
