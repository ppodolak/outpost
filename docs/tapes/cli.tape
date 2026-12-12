# The command line in the demo: every action is scriptable, with --json.
# Regenerate from the repo root: vhs docs/tapes/cli.tape
Output docs/assets/cli.gif
Require outpost
Require jq

Set Shell "bash"
Set FontSize 16
Set Width 1200
Set Height 600
Set Padding 20
Set Theme "Catppuccin Mocha"
Set TypingSpeed 45ms
Set WindowBar Colorful

Hide
Type "export HOME=$(mktemp -d) PS1='\[\e[36m\]$ \[\e[0m\]' && alias outpost='outpost --demo' && clear" Enter
Show

Sleep 500ms
Type "outpost chat channels --unread" Sleep 300ms Enter
Sleep 2s
Type "outpost unread --format '✉ {mentions} mentions · desk {desk}'" Sleep 300ms Enter
Sleep 2s
Type "outpost chat send '#backend' 'deploy is out 🚀'" Sleep 300ms Enter
Sleep 2s
Type "outpost desk list --json | jq -r '.[] | [.waiting_since, .customer, .subject] | @tsv'" Sleep 300ms Enter
Sleep 4s
Type "clear" Enter
Type "outpost analytics --days 30" Sleep 300ms Enter
Sleep 4s
