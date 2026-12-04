#!/bin/sh
# The `rex` dffy finds through REX_BIN_DIR. Each call appends its arguments
# to `$STUB/calls`, one call a line. `config check` fails when the test put
# a `check-fails` file in $STUB, printing that file as its report.
d="$STUB"
echo "$*" >> "$d/calls"
case "$1 $2" in
  "config check")
    if [ -f "$d/check-fails" ]; then
      cat "$d/check-fails"
      echo 'Error: the configuration has errors' >&2
      exit 1
    fi
    echo '{"exists":true,"bindings":0,"actions":[],"diagnostics":[]}'
    exit 0 ;;
  "config reload")
    echo 'generation: 2'
    exit 0 ;;
esac
echo "rex stub: unexpected call: $*" >&2
exit 2
