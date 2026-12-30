#!/usr/bin/env bash
# Builds the getting started page into _site: the page, plus the app's own screens with sample flights.
set -euo pipefail
cd "$(dirname "$0")/.."
rm -rf _site
cp -r site _site
cp app/icons/icon.svg _site/
cp -r ui _site/app
mv _site/demo.js _site/app/
sed -i 's|<script src="app.js">|<script src="demo.js"></script>\n&|' _site/app/index.html
cargo run -q --example demo -p watchdog-core > _site/app/demo.json
