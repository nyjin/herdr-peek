#!/bin/sh
# A stand-in for peek's PowerShell host (`src/wsl/host.ps1`) in `tests/wsl_host.rs`, run as `sh <this file>`: the same
# line protocol, with the clipboard kept in files under $FAKE_DIR so it outlives a restart.
#
# - $FAKE_DIR/starts: one line per start. $FAKE_DIR/asked: every request line.
# - $FAKE_DIR/seq: the sequence number, raised by SET and SETPNG. $FAKE_DIR/text: the text, as base64.
#   $FAKE_DIR/png: the last SETPNG path, as base64. $FAKE_DIR/marker: a "do not record" format the copy carries;
#   LOOK then answers it instead of the text, as the host does.
# - $FAKE_EXIT_AFTER=n: an instance exits after its n-th reply. $FAKE_SILENT=1: after its first reply, it reads one
#   more request and never answers it (a hung clipboard call).
#   $FAKE_DIE=1: it exits at every request without answering. $FAKE_STRAY=1: a line that is no reply (a warning)
#   goes out before each reply. $FAKE_DELAY=<seconds>: each reply waits that long (a cold or busy PowerShell).
# - $FAKE_DARK and $FAKE_DBLCLICK: the answers to DARK and DBLCLICK; unset, they answer ERR.
#
# Replies end in CR LF, as `powershell.exe`'s do.
dir=$FAKE_DIR
echo start >>"$dir/starts"
[ -f "$dir/seq" ] || echo 0 >"$dir/seq"
replies=0

err() {
    printf 'ERR %s\r\n' "$(printf '%s' "$1" | base64 | tr -d '\n')"
}

bump() {
    echo $(($(cat "$dir/seq") + 1)) >"$dir/seq"
}

while IFS= read -r line; do
    echo "$line" >>"$dir/asked"
    if [ -n "$FAKE_DIE" ]; then
        exit 1
    fi
    if [ -n "$FAKE_SILENT" ] && [ "$replies" -ge 1 ]; then
        exec sleep 1000
    fi
    if [ -n "$FAKE_DELAY" ]; then
        sleep "$FAKE_DELAY"
    fi
    if [ -n "$FAKE_STRAY" ]; then
        printf 'WARNING: a stray line\r\n'
    fi
    verb=${line%% *}
    arg=${line#* }
    [ "$verb" = "$line" ] && arg=
    case $verb in
        SEQ) printf 'OK %s\r\n' "$(cat "$dir/seq")" ;;
        GET) printf 'OK %s\r\n' "$(cat "$dir/text" 2>/dev/null)" ;;
        LOOK)
            if [ -f "$dir/marker" ]; then
                printf 'OK %s !%s\r\n' "$(cat "$dir/seq")" "$(cat "$dir/marker")"
            else
                printf 'OK %s %s\r\n' "$(cat "$dir/seq")" "$(cat "$dir/text" 2>/dev/null)"
            fi
            ;;
        SET) printf '%s' "$arg" >"$dir/text" && bump && printf 'OK\r\n' ;;
        SETPNG) printf '%s' "$arg" >"$dir/png" && rm -f "$dir/text" && bump && printf 'OK\r\n' ;;
        DARK) if [ -n "$FAKE_DARK" ]; then printf 'OK %s\r\n' "$FAKE_DARK"; else err "no theme value"; fi ;;
        DBLCLICK) if [ -n "$FAKE_DBLCLICK" ]; then printf 'OK %s\r\n' "$FAKE_DBLCLICK"; else err "no setting"; fi ;;
        *) err "unknown request: $verb" ;;
    esac
    replies=$((replies + 1))
    if [ -n "$FAKE_EXIT_AFTER" ] && [ "$replies" -ge "$FAKE_EXIT_AFTER" ]; then
        exit 0
    fi
done
