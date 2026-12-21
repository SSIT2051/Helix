import unittest

from sync_sources import (
    build_catalogue,
    hydra_entries,
    humanize,
    merge_sources,
    normalize_url,
    yamata_entries,
)


class NormalizeUrlTests(unittest.TestCase):
    def test_lowercases_host_and_drops_trailing_slash(self):
        self.assertEqual(
            normalize_url("HTTPS://Example.COM/feed/"),
            "https://example.com/feed",
        )

    def test_rejects_non_http_urls(self):
        self.assertEqual(normalize_url("magnet:?xt=urn:btih:abc"), "")
        self.assertEqual(normalize_url("example.com/feed.json"), "")


class EntryTests(unittest.TestCase):
    def test_hydra_titles_come_from_the_feed_name(self):
        entries = hydra_entries(
            {
                "https://hydralinks.cloud/sources/fitgirl.json": (
                    "https://mirror.example/fitgirl.json"
                )
            }
        )
        self.assertEqual(entries[0]["title"], "FitGirl")
        self.assertEqual(entries[0]["origins"], ["hydra"])
        self.assertEqual(entries[0]["mirrorUrl"], "https://mirror.example/fitgirl.json")

    def test_yamata_keeps_tags_and_drops_invalid_urls(self):
        entries = yamata_entries(
            [
                {
                    "title": "Archive.org",
                    "description": "ROMs",
                    "url": "https://example.com/archive.json",
                    "tags": ["verified", 3],
                },
                {"title": "No URL"},
            ]
        )
        self.assertEqual(len(entries), 1)
        self.assertEqual(entries[0]["tags"], ["verified"])

    def test_humanize_handles_separators(self):
        self.assertEqual(humanize("my-cool_source"), "My Cool Source")
        self.assertEqual(humanize("FitGirl"), "FitGirl")


class MergeTests(unittest.TestCase):
    def test_same_url_merges_origins_and_tags(self):
        sources = merge_sources(
            [
                {
                    "id": "hydra-one",
                    "title": "One",
                    "url": "https://example.com/one.json",
                    "origins": ["hydra"],
                    "tags": ["hydra"],
                }
            ],
            [
                {
                    "id": "yamata-one",
                    "title": "One",
                    "url": "https://EXAMPLE.com/one.json/",
                    "origins": ["yamata"],
                    "tags": ["verified"],
                }
            ],
        )
        self.assertEqual(len(sources), 1)
        self.assertEqual(sources[0]["origins"], ["hydra", "yamata"])
        self.assertEqual(sources[0]["tags"], ["hydra", "verified"])

    def test_build_catalogue_counts_and_sorts(self):
        catalogue = build_catalogue(
            [{"title": "Zeta", "url": "https://example.com/z.json"}],
            {
                "https://hydralinks.cloud/sources/alpha.json": (
                    "https://mirror.example/alpha.json"
                )
            },
        )
        self.assertEqual(catalogue["count"], 2)
        self.assertEqual(
            [source["title"] for source in catalogue["sources"]],
            ["Alpha", "Zeta"],
        )


if __name__ == "__main__":
    unittest.main()
