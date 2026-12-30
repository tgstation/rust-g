#!/bin/bash
set -euo pipefail

# Detect OS
# In GitHub Actions Windows runners with Git Bash, OSTYPE is "msys"
# On Windows 2025+ runners, bash may resolve to WSL where OSTYPE is "linux-gnu",
# but OS=Windows_NT is still inherited from the Windows environment.
if [[ "$OSTYPE" == "msys"* || "$OSTYPE" == "win32" || "${OS:-}" == "Windows_NT" ]]; then
    IS_WINDOWS=1
    BYOND_SUFFIX=""
else
    IS_WINDOWS=0
    BYOND_SUFFIX="_linux"
fi

if [ -d "$HOME/BYOND/byond/bin" ] && grep -Fxq "${BYOND_MAJOR}.${BYOND_MINOR}" $HOME/BYOND/version.txt 2>/dev/null;
then
    echo "Using cached directory."
else
    echo "Setting up BYOND."
    rm -rf "$HOME/BYOND"
    mkdir -p "$HOME/BYOND"
    cd "$HOME/BYOND"

    if ! curl --connect-timeout 2 --max-time 8 "https://byond-builds.dm-lang.org/${BYOND_MAJOR}/${BYOND_MAJOR}.${BYOND_MINOR}_byond${BYOND_SUFFIX}.zip" -o byond.zip -A "GitHub Actions/1.0"; then
        echo "Mirror download failed, falling back to byond.com"
        if ! curl --connect-timeout 2 --max-time 8 "http://www.byond.com/download/build/${BYOND_MAJOR}/${BYOND_MAJOR}.${BYOND_MINOR}_byond${BYOND_SUFFIX}.zip" -o byond.zip -A "GitHub Actions/1.0"; then
            echo "BYOND download failed too :("
            exit 1
        fi
    fi

    if [[ "$IS_WINDOWS" -eq 1 && -x "${SYSTEMROOT:-}/System32/tar.exe" ]]; then
        "$SYSTEMROOT/System32/tar.exe" -xf byond.zip
    else
        unzip byond.zip
    fi
    rm byond.zip

    if [ "$IS_WINDOWS" -eq 0 ]; then
        cd byond
        make here
        cd ..
    fi

    echo "$BYOND_MAJOR.$BYOND_MINOR" > "$HOME/BYOND/version.txt"
    cd ~/
fi
