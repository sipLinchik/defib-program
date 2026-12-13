#!/bin/sh
set -a; . /home/dev/defib/secrets/defib.env; set +a
cd "$(dirname "$0")"
CAP=400 exec node collect.mjs >> collect.log 2>&1
