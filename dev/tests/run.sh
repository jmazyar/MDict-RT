#!/usr/bin/env bash
# Runs the browser tests. Used by the browser-tests service in dev/compose.yaml.
set -euo pipefail
cd "$(dirname "$0")"
for attempt in 1 2 3 4 5; do
  pip install --quiet --disable-pip-version-check --root-user-action=ignore playwright==1.49.1 && break
  [ "$attempt" = 5 ] && exit 1
  sleep 3
done
status=0
for test in test_app.py test_web.py; do
  echo "== $test"
  python "$test" || status=1
done
exit "$status"
