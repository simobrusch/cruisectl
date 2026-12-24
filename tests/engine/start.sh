#!/bin/sh
# Starts the program that is linked next to this script with a home of its own.
# Each test links both into its temp folder, since the environment of the test
# process is shared by all tests. Files in that folder switch things on.
home=$(dirname "$0")
echo $$ >>"$home/started"
if [ -f "$home/ends-at-once" ]; then
    exit 0
fi
unset XDG_CONFIG_HOME XDG_DATA_HOME CRUISECTL_JIRA_TOKEN CRUISECTL_GITHUB_TOKEN
export HOME="$home" TMPDIR="$home" XDG_RUNTIME_DIR="$home/run" SHELL="$home/shell"
# Leads nowhere, so that no engine finds the real keyring.
export DBUS_SESSION_BUS_ADDRESS="unix:path=$home/no-keyring"
case "$0" in
*-elsewhere) unset XDG_RUNTIME_DIR ;;
esac
if [ -f "$home/token" ]; then
    CRUISECTL_JIRA_TOKEN=$(cat "$home/token")
    export CRUISECTL_JIRA_TOKEN
fi
if [ -f "$home/ignores-signals" ]; then
    # What runs from here on inherits this.
    trap '' HUP INT QUIT TSTP TTIN TTOU
fi
exec "$home/cruisectl" "$@"
