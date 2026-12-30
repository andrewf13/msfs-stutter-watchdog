#!/usr/bin/env bash
# Downloads the exact PresentMon this app was built against, and refuses anything else.
set -euo pipefail
cd "$(dirname "$0")/../app/bin"
version=2.6.0
sum=b2a706bc6ad475749e3b7e3409263aa1e6906d45bdcf993f6dbc0f660188f1af
curl -fsSL --retry 3 -o PresentMon.exe "https://github.com/GameTechDev/PresentMon/releases/download/v$version/PresentMon-$version-x64.exe"
echo "$sum  PresentMon.exe" | sha256sum -c -
