#!/bin/sh
# Stamped from the last commit that touched the program, so song-only releases don't offer an app update.
TZ=UTC git -c core.abbrev=7 log -1 --date=format-local:%Y%m%d.%H%M%S --format=%cd-%h -- src Cargo.toml Cargo.lock build.rs installer assets
