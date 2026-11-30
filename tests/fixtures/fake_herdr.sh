#!/bin/sh
# Stand-in for the herdr CLI in tests/link.rs, run as PEEK_HERDR="sh <this file>".
#
# Logs each call to $FAKE_LOG as one line, every argument followed by the unit separator (0x1f), so arguments with
# spaces survive. Answers the calls peek makes:
#   pane list          $FAKE_PANES_JSON (a JSON array) when set, else the panes in $FAKE_PANE_IDS
#                      (space-separated); plus every pane this fake opened
#   pane get <id>      {"result":{"pane":$FAKE_PANE}}
#   pane read <id> ... the file $FAKE_SCREENS/<id with : as _>, or nothing
#   plugin pane open   waits 0.3 s (a real open takes a moment, which widens the window concurrent clicks race in),
#                      then answers a new pane id and remembers it next to the log
#                      (refused, exit 1, when $FAKE_REFUSE_POPUP is set and the placement is popup, and at any
#                      placement when $FAKE_REFUSE_OPEN is set)
#   notification show fails (exit 1, a message on stderr) when $FAKE_NOTIFY_FAILS is set
#   config check       fails (exit 1, issues on stdout) when $FAKE_CONFIG_CHECK_FAILS is set
# Anything else (notification show, or peek's PEEK_OPEN pointed here) is only logged.
us=$(printf '\037')
line=""
for arg in "$@"; do
  line="$line$arg$us"
done
printf '%s\n' "$line" >> "$FAKE_LOG"

opened="$FAKE_LOG.opened"
case "$1 $2 $3" in
  "pane list "*)
    ids="${FAKE_PANE_IDS:-}"
    panes=""
    if [ -n "${FAKE_PANES_JSON:-}" ]; then
      ids=""
      panes=$(printf '%s' "$FAKE_PANES_JSON" | sed 's/^\[//; s/\]$//')
    fi
    [ -f "$opened" ] && ids="$ids $(cat "$opened")"
    for id in $ids; do
      panes="$panes${panes:+,}{\"pane_id\":\"$id\"}"
    done
    printf '{"result":{"panes":[%s]}}\n' "$panes"
    ;;
  "pane read "*)
    cat "${FAKE_SCREENS:-/nonexistent}/$(printf '%s' "$3" | tr ':' '_')" 2>/dev/null
    ;;
  "config check "*)
    if [ -n "${FAKE_CONFIG_CHECK_FAILS:-}" ]; then
      echo "config: issues found"
      exit 1
    fi
    echo "config: ok"
    ;;
  "notification show "*)
    if [ -n "${FAKE_NOTIFY_FAILS:-}" ]; then
      echo "no notifications here" >&2
      exit 1
    fi
    ;;
  "pane get "*)
    pane="${FAKE_PANE:-}"
    [ -n "$pane" ] || pane='{}'
    printf '{"result":{"pane":%s}}\n' "$pane"
    ;;
  "plugin pane open")
    if [ -n "${FAKE_REFUSE_OPEN:-}" ]; then
      echo "no client attached" >&2
      exit 1
    fi
    if [ -n "${FAKE_REFUSE_POPUP:-}" ] && printf '%s' "$line" | grep -q "popup"; then
      echo "invalid value 'popup' for '--placement'" >&2
      exit 1
    fi
    sleep 0.3
    pane="w1:v$$"
    printf '%s\n' "$pane" >> "$opened"
    printf '{"result":{"plugin_pane":{"pane":{"pane_id":"%s"}}}}\n' "$pane"
    ;;
esac
