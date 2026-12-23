#!/bin/sh
# Plays every AI program in the tests, which link it into a folder under the
# name of the program. It writes down how it was started, then does what the
# files in that folder say. A real AI program is never started.
home=$(dirname "$(dirname "$0")")
name=$(basename "$0")

# A question about the program itself, if it has an answer.
for words in "--version" "auth status" "auth list" "mcp list" "debug config"; do
    file="$home/$name/$(echo "$words" | tr ' ' '-')"
    case " $* " in
    *" $words "*)
        [ -f "$file" ] || continue
        echo "$*" >>"$home/questions"
        env >>"$home/question-env"
        [ -f "$home/slow-questions" ] && sleep 1000
        cat "$file"
        exit "$(cat "$file.code" 2>/dev/null || echo 0)"
        ;;
    esac
done

number=1
while [ -f "$home/args-$number" ]; do number=$((number + 1)); done
printf '%s\n' "$@" >"$home/args-$number"
env >"$home/env-$number"
pwd >"$home/folder-$number"
ls -A >"$home/files-$number"
# Its own id, its session and its terminal.
awk '{ print $1, $6, $7 }' "/proc/$$/stat" >"$home/session-$number"
stat -c %a . >"$home/mode-$number"

# Where it would send the text.
if [ -n "$COPILOT_PROVIDERS_CONFIG" ]; then
    cat "$COPILOT_PROVIDERS_CONFIG" >"$home/providers-$number"
    stat -c %a "$COPILOT_PROVIDERS_CONFIG" >"$home/providers-mode-$number"
fi
if [ -n "$OPENCODE_CONFIG_DIR" ]; then
    ls -A "$OPENCODE_CONFIG_DIR" >"$home/settings-files-$number"
fi

# Keys that are not in the environment.
cat ../key-* >"$home/keys-$number" 2>/dev/null
stat -c %a ../key-* >"$home/key-modes-$number" 2>/dev/null

# Copilot keeps what was said in its home.
if [ -n "$COPILOT_HOME" ]; then
    ls -A "$COPILOT_HOME" >"$home/copilot-home-$number"
    cat "$COPILOT_HOME/settings.json" >"$home/copilot-settings-$number"
    mkdir -p "$COPILOT_HOME/session-state/$number"
    echo said >"$COPILOT_HOME/session-store.db"
fi

case $(cat "$home/behavior" 2>/dev/null) in
stubborn)
    trap '' INT TERM
    sleep 1000 &
    echo "$! $$" >"$home/pids"
    while :; do sleep 1; done
    ;;
polite)
    # Its child ignores the signal, as a program behind a wrapper may do.
    (
        trap '' INT TERM
        exec sleep 1000
    ) &
    echo "$! $$" >"$home/pids"
    trap 'echo interrupted >"$home/interrupted"; exit 130' INT
    while :; do sleep 0.05; done
    ;;
endless)
    echo "$$" >"$home/pids"
    exec yes "endless text"
    ;;
runaway)
    # Leaves the group, as a server in the background does.
    setsid sleep 1000 >/dev/null 2>&1 &
    echo "$!" >"$home/pids"
    [ -f "$home/stay" ] && while :; do sleep 0.05; done
    cat >"$home/input-$number"
    ;;
flood)
    # Reads nothing, and doesn't notice that nobody listens.
    trap '' PIPE
    echo "$$" >"$home/pids"
    text=$(head -c 4000 /dev/zero | tr '\0' x)
    while :; do echo "$text" 2>/dev/null; done
    ;;
slow)
    cat >"$home/input-$number"
    sleep 0.7
    ;;
deaf)
    # Ends without reading.
    ;;
untidy)
    # Leaves a file, and a child that holds the output open.
    echo secret >left-behind
    sleep 1000 &
    echo "$!" >"$home/pids"
    cat >"$home/input-$number"
    ;;
*) cat >"$home/input-$number" ;;
esac

if [ -n "$COPILOT_HOME" ]; then
    [ -d "$COPILOT_HOME/session-state/$number" ] || touch "$home/lost"
fi
[ -f "$home/errors" ] && cat "$home/errors" >&2
if [ -f "$home/output-$number" ]; then
    cat "$home/output-$number"
else
    cat "$home/output"
fi
if [ "$(cat "$home/behavior" 2>/dev/null)" = lingering ]; then
    echo "$$" >"$home/pids"
    exec >&- 2>&-
    while :; do sleep 0.05; done
fi
if [ "$(cat "$home/behavior" 2>/dev/null)" = half-closed ]; then
    # Has nothing more to say, but could still report an error.
    echo "$$" >"$home/pids"
    exec >&-
    while :; do sleep 0.05; done
fi
exit "$(cat "$home/code-$number" 2>/dev/null || cat "$home/code" 2>/dev/null || echo 0)"
