#!/bin/sh
# Builds assets/seerr.css from Seerr's Tailwind setup. Needs Node.js only while building.
set -e
cd "$(dirname "$0")/../.."
npx tailwindcss -c rust/tailwind.config.js -i rust/styles.css -o rust/assets/seerr.css --minify
