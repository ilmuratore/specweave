#!/usr/bin/env sh
set -eu

# Installs a SpecWeave archive built by script/bundle-linux into ~/.local/.
# Usage: SPECWEAVE_BUNDLE_PATH=target/release/specweave-linux-x86_64.tar.gz script/install.sh

main() {
    if [ "$(uname -s)" != "Linux" ]; then
        echo "script/install.sh installs SpecWeave on Linux only."
        exit 1
    fi
    if [ -z "${SPECWEAVE_BUNDLE_PATH:-}" ] || [ ! -f "$SPECWEAVE_BUNDLE_PATH" ]; then
        echo "Set SPECWEAVE_BUNDLE_PATH to an archive built by script/bundle-linux."
        exit 1
    fi

    channel="${SPECWEAVE_CHANNEL:-stable}"
    case "$channel" in
        stable) suffix=""; app_id="io.github.ilmuratore.SpecWeave" ;;
        preview) suffix="-preview"; app_id="io.github.ilmuratore.SpecWeave-Preview" ;;
        nightly) suffix="-nightly"; app_id="io.github.ilmuratore.SpecWeave-Nightly" ;;
        dev) suffix="-dev"; app_id="io.github.ilmuratore.SpecWeave-Dev" ;;
        *) echo "Unknown release channel: $channel"; exit 1 ;;
    esac
    app_dir="$HOME/.local/specweave$suffix.app"

    rm -rf "$app_dir"
    mkdir -p "$HOME/.local"
    tar -xzf "$SPECWEAVE_BUNDLE_PATH" -C "$HOME/.local/"

    editor="$app_dir/libexec/specweave-editor"
    if command -v ldd >/dev/null 2>&1; then
        missing="$(ldd "$editor" 2>/dev/null | sed -n 's/^[[:space:]]*\(.*\) => not found$/\1/p')"
        if [ -n "$missing" ]; then
            echo "Warning: your system is missing libraries that SpecWeave needs:"
            echo "$missing" | sed 's/^/    /'
            echo "Install them with your package manager, or SpecWeave will fail to start."
        fi
    fi

    mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications"
    ln -sf "$app_dir/bin/specweave" "$HOME/.local/bin/specweave"

    desktop_file="$HOME/.local/share/applications/$app_id.desktop"
    cp "$app_dir/share/applications/$app_id.desktop" "$desktop_file"
    sed -i "s|Icon=$app_id|Icon=$app_dir/share/icons/hicolor/512x512/apps/$app_id.png|g" "$desktop_file"
    sed -i "s|Exec=specweave|Exec=$app_dir/bin/specweave|g" "$desktop_file"

    if [ "$(command -v specweave)" = "$HOME/.local/bin/specweave" ]; then
        echo "SpecWeave has been installed. Run with 'specweave'"
    else
        echo "SpecWeave has been installed. Add ~/.local/bin to your PATH to run it with 'specweave'."
    fi
}

main "$@"
