#!/usr/bin/env sh
set -eu

# Uninstalls SpecWeave installed with script/install.sh.

main() {
    if [ "$(uname -s)" != "Linux" ]; then
        echo "script/uninstall.sh uninstalls SpecWeave on Linux only."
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
    data_dir="${XDG_DATA_HOME:-$HOME/.local/share}/specweave"

    rm -rf "$HOME/.local/specweave$suffix.app"
    rm -f "$HOME/.local/share/applications/$app_id.desktop"
    rm -rf "$data_dir/db/0-$channel"
    rm -f "$data_dir/zed-$channel.sock"

    if ! ls -d "$HOME/.local/specweave"*.app >/dev/null 2>&1; then
        rm -f "$HOME/.local/bin/specweave"
        rm -rf "$data_dir"
        printf "Do you want to keep your SpecWeave preferences? [Y/n] "
        read -r response
        case "$response" in
            [nN]|[nN][oO])
                rm -rf "${XDG_CONFIG_HOME:-$HOME/.config}/specweave"
                echo "Preferences removed."
                ;;
            *)
                echo "Preferences kept."
                ;;
        esac
    fi

    echo "SpecWeave has been uninstalled"
}

main "$@"
