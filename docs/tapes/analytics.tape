# Analytics in the demo: tiles, charts, teammates; r switches 7 / 30 / 90 days.
# Regenerate from the repo root: vhs docs/tapes/analytics.tape
Output docs/assets/analytics.gif
Require outpost

Set Shell "bash"
Set FontSize 15
Set Width 1200
Set Height 760
Set Padding 16
Set Theme "Catppuccin Mocha"
Set WindowBar Colorful

Hide
Type "export HOME=$(mktemp -d) && clear" Enter
Type "outpost --demo" Enter
Sleep 1.5s
Show

Sleep 1s
Type "4" Sleep 3s
Type "r" Sleep 3s
Type "r" Sleep 3s
Type "q"
Sleep 300ms
