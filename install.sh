#!/bin/sh
# Install Helix without touching an existing Hydra install.
#
#   curl -fsSL https://raw.githubusercontent.com/SSIT2051/Helix/main/install.sh | sh
#
# Order: GitHub release asset (no login needed), then the newest successful
# Build (Helix) artifact when HELIX_FROM_ARTIFACT=1 and `gh auth login` is set.
# A source build only runs with HELIX_FROM_SOURCE=1; the default never builds.
set -eu

REPO="${HELIX_REPO:-SSIT2051/Helix}"
BIN_DIR="${HELIX_BIN_DIR:-$HOME/.local/bin}"
APP_DIR="${HELIX_APP_DIR:-$HOME/.local/share/helix}"
DESKTOP_DIR="${HELIX_DESKTOP_DIR:-$HOME/.local/share/applications}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT INT TERM

say() { printf '%s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "missing $1"; }

need curl
need uname
mkdir -p "$BIN_DIR" "$APP_DIR"

case "$(uname -s)" in
    Linux) os=linux ;;
    Darwin) os=macos ;;
    *) die "unsupported system: $(uname -s); use the Windows zip or build from source" ;;
esac

install_appimage() {
    src="$1"
    cp "$src" "$APP_DIR/Helix.AppImage"
    chmod 755 "$APP_DIR/Helix.AppImage"
    # AppImages need FUSE. Without it, extract and run instead of failing.
    printf '%s\n' \
        '#!/bin/sh' \
        "app=\"$APP_DIR/Helix.AppImage\"" \
        'if [ -e /dev/fuse ] && command -v fusermount >/dev/null 2>&1; then' \
        '    exec "$app" "$@"' \
        'fi' \
        'APPIMAGE_EXTRACT_AND_RUN=1 exec "$app" "$@"' > "$BIN_DIR/helix"
    chmod 755 "$BIN_DIR/helix"
    say "installed $BIN_DIR/helix (AppImage)"
}

install_deb() {
    src="$1"
    need dpkg-deb
    dpkg-deb -x "$src" "$APP_DIR"
    if [ -x "$APP_DIR/opt/helix/hydra" ]; then
        target="$APP_DIR/opt/helix/hydra"
    else
        target="$APP_DIR/opt/hydra-neo/hydra"
    fi
    [ -x "$target" ] || { echo "deb payload has no launcher binary" >&2; exit 1; }
    ln -sf "$target" "$BIN_DIR/helix"
    say "installed $BIN_DIR/helix (deb payload)"
}

install_binary() {
    src="$1"
    cp "$src" "$APP_DIR/helix"
    chmod 755 "$APP_DIR/helix"
    ln -sf "$APP_DIR/helix" "$BIN_DIR/helix"
    say "installed $BIN_DIR/helix"
}

install_from_source() {
    say "building the current main branch from source"
    need git
    need cargo
    git clone --depth 1 "https://github.com/$REPO.git" "$TMP/src"
    (cd "$TMP/src" && cargo build --release -p hydra-gpui)
    install_binary "$TMP/src/target/release/hydra"
}

installed=0
tag=""
release_checked=0
latest_download="https://github.com/$REPO/releases/latest/download"

# The unauthenticated API is rate-limited by IP. A logged-in gh client gets
# the same JSON through its token, and the stable asset names below need no
# API at all.
fetch_release_json() {
    curl -fsSL -H 'Accept: application/vnd.github+json' \
        "https://api.github.com/repos/$REPO/releases/latest" -o "$TMP/release.json" 2>/dev/null && return 0
    if command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
        gh api "repos/$REPO/releases/latest" > "$TMP/release.json" 2>/dev/null && return 0
    fi
    return 1
}

# The release pages are public. The latest release redirect gives the tag and
# the expanded assets fragment lists the versioned filenames, so this path
# works without a token and without the API rate limit.
release_asset_from_pages() {
    tag_url="$(curl -fsSI "https://github.com/$REPO/releases/latest" 2>/dev/null |
        awk 'tolower($1) == "location:" { print $2 }' | tr -d '\r' | tail -1 || true)"
    [ -n "$tag_url" ] || return 1
    tag="${tag_url##*/}"
    [ -n "$tag" ] || return 1
    html="$(curl -fsSL "https://github.com/$REPO/releases/expanded_assets/$tag" 2>/dev/null || true)"
    [ -n "$html" ] || return 1
    if [ "$os" = linux ]; then
        path="$(printf '%s\n' "$html" | grep -oE "/$REPO/releases/download/[^\"]+\.AppImage" | head -1 || true)"
        [ -n "$path" ] || path="$(printf '%s\n' "$html" | grep -oE "/$REPO/releases/download/[^\"]+\.deb" | head -1 || true)"
    fi
    [ -n "${path:-}" ] || return 1
    asset="https://github.com$path"
    return 0
}

# 1. A GitHub release asset.
say "checking GitHub releases for $REPO"
asset=""
if [ "${HELIX_FROM_SOURCE:-0}" = 1 ] || [ "${HELIX_FROM_ARTIFACT:-0}" = 1 ]; then
    say "skipping the latest release because a build channel was requested"
else
    if fetch_release_json; then
        release_checked=1
        tag="$(grep -o '"tag_name": *"[^"]*"' "$TMP/release.json" | head -1 | cut -d'"' -f4 || true)"
        [ -n "$tag" ] && say "latest release: $tag"
        urls="$(grep -o '"browser_download_url": *"[^"]*"' "$TMP/release.json" | cut -d'"' -f4 || true)"
        if [ "$os" = linux ]; then
            asset="$(printf '%s\n' "$urls" | grep -E '\.AppImage$' | head -1 || true)"
            [ -n "$asset" ] || asset="$(printf '%s\n' "$urls" | grep -E '\.deb$' | head -1 || true)"
        fi
        if [ -z "$asset" ]; then
            say "no Linux package in the latest release"
        fi
    else
        say "could not read the GitHub API; trying the latest release download URL"
    fi

    # The API-free path: releases/latest/download/<stable-name> redirects to
    # the newest release asset and is not subject to the API rate limit.
    if [ "$os" = linux ]; then
        say "downloading the latest Linux package (this can take a minute)"
        for candidate in "$asset" \
            "$latest_download/Helix-x86_64.AppImage" \
            "$latest_download/Helix-amd64.deb"; do
            [ -n "$candidate" ] || continue
            rm -f "$TMP/package"
            if curl -fL --progress-bar --retry 3 --retry-delay 2 \
                "$candidate" -o "$TMP/package"; then
                asset="$candidate"
                break
            fi
        done
        # If the API was rate-limited and the release has no stable alias,
        # read the public release pages and use the versioned filename.
        if [ ! -f "$TMP/package" ] && release_asset_from_pages; then
            release_checked=1
            say "latest release: $tag"
            if curl -fL --progress-bar --retry 3 --retry-delay 2 \
                "$asset" -o "$TMP/package"; then
                :
            else
                asset=""
            fi
        fi
    fi

    if [ -f "$TMP/package" ] && [ -n "$asset" ]; then
        say "installing $(basename "$asset")"
        case "$asset" in
            *.AppImage) install_appimage "$TMP/package" ;;
            *.deb) install_deb "$TMP/package" ;;
        esac
        installed=1
    fi
fi

# 2. The newest CI build artifact. Artifacts need an authenticated gh client,
#    so this only runs when explicitly requested.
if [ "$installed" -eq 0 ] && [ "${HELIX_FROM_ARTIFACT:-0}" = 1 ] &&
    command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
    say "looking for the newest build artifact"
    name="helix-linux-x86_64"
    # A cancelled macOS job marks the whole run failed even when the Linux
    # artifact was built, so scan recent runs instead of only successful ones.
    runs="$(gh run list --repo "$REPO" --workflow build.yml --limit 20 --json databaseId --jq '.[].databaseId' 2>/dev/null || true)"
    for run in $runs; do
        rm -rf "$TMP/artifact"
        if gh run download "$run" --repo "$REPO" --name "$name" --dir "$TMP/artifact" 2>/dev/null; then
            appimage="$(find "$TMP/artifact" -type f -name '*.AppImage' | head -1)"
            deb="$(find "$TMP/artifact" -type f -name '*.deb' | head -1)"
            if [ -n "$appimage" ]; then
                install_appimage "$appimage"
                installed=1
                break
            elif [ -n "$deb" ]; then
                install_deb "$deb"
                installed=1
                break
            fi
        fi
    done
fi

# 3. Build from source only when explicitly requested. The default install
#    never compiles anything.
if [ "$installed" -eq 0 ] && [ "${HELIX_FROM_SOURCE:-0}" = 1 ]; then
    install_from_source
    installed=1
fi

if [ "$installed" -eq 0 ] && [ ! -x "$BIN_DIR/helix" ]; then
    die "no Linux package found; download one from https://github.com/$REPO/releases or rerun with HELIX_FROM_SOURCE=1"
fi

# A desktop entry named helix.desktop, not Hydra's. It deliberately does not
# claim hydralauncher:// so an installed Hydra keeps its handler.
ICON="$APP_DIR/helix.png"
if [ ! -f "$ICON" ]; then
    curl -fsSL "https://raw.githubusercontent.com/$REPO/main/crates/hydra-gpui/resources/hydra.png" \
        -o "$ICON" 2>/dev/null || true
fi
mkdir -p "$DESKTOP_DIR"
cat > "$DESKTOP_DIR/helix.desktop" <<DESKTOP
[Desktop Entry]
Name=Helix
Comment=Free game launcher
Exec=$BIN_DIR/helix %U
Terminal=false
Type=Application
Icon=$ICON
StartupWMClass=helix
Categories=Game;
DESKTOP
chmod 644 "$DESKTOP_DIR/helix.desktop"
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$DESKTOP_DIR" >/dev/null 2>&1 || true
fi

if [ "$installed" -eq 1 ] && [ -n "${tag:-}" ]; then
    say "Helix $tag is installed. Run: $BIN_DIR/helix"
elif [ "$installed" -eq 1 ]; then
    say "Helix is installed. Run: $BIN_DIR/helix"
else
    say "Helix is already installed at $BIN_DIR/helix; no newer package was installed."
    if [ "$release_checked" -eq 1 ] && [ -n "$tag" ]; then
        say "The latest release ($tag) has no newer Linux package."
    elif [ "$release_checked" -eq 1 ]; then
        say "The latest release has no Linux package."
    else
        say "Could not check GitHub releases, so the installed version was left unchanged."
    fi
    say "To build the current main branch: curl -fsSL https://raw.githubusercontent.com/$REPO/main/install.sh | HELIX_FROM_SOURCE=1 sh"
fi
say "Data stays in ~/.config/helix-native; Hydra's data is untouched."
