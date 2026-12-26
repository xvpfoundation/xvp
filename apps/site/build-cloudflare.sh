#!/usr/bin/env bash
# Workers Builds installs apps/site dependencies before running this command.
set -euo pipefail
cd "$(dirname "$0")"
node build.mjs --frontend-only
node prepare-deploy.mjs
