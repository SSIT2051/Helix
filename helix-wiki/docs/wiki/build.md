# Build from source

## Launcher

```sh
cargo build --release
cargo test
```

The GPUI build needs the desktop development packages for your platform. CI builds the release artifacts.

## Docs

```sh
cd helix-wiki
npm ci
npm run build
```

The build refreshes `docs/public/sources.json` from the united source script first.

## Community site

```sh
cd helix-site
npm ci
npm run build
```

## Sources

```sh
python3 scripts/sync_sources.py --out data/sources.json
python3 -m unittest discover -s scripts -p 'test_*.py'
```

The GitHub Actions workflow `.github/workflows/sync-sources.yml` runs the same commands every two days.
