# Help desk in the demo: triage, assign, reply in $EDITOR, confirm, close.
# Regenerate from the repo root: vhs docs/tapes/desk.tape
Output docs/assets/desk.gif
Require outpost
Require vim

Set Shell "bash"
Set FontSize 15
Set Width 1200
Set Height 680
Set Padding 16
Set Theme "Catppuccin Mocha"
Set TypingSpeed 60ms
Set WindowBar Colorful

Hide
Type "export HOME=$(mktemp -d) EDITOR=vim VIMINIT='set nocompatible shortmess+=F' && clear" Enter
Type "outpost --demo" Enter
Sleep 1.5s
Show

Sleep 1s
Type "3" Sleep 1.5s
Type "j" Sleep 900ms
Type "j" Sleep 900ms
Type "k" Sleep 900ms
Type "k" Sleep 1.2s
Type "A" Sleep 1.5s
Type "r" Sleep 1.5s
Type "G" Sleep 400ms
Type "o" Sleep 300ms
Type "Hi Jan, we've reissued the invoice with reverse charge. It's attached to this thread." Sleep 600ms
Escape Sleep 300ms
Type ":wq" Sleep 400ms
Enter Sleep 2s
Type "y" Sleep 2s
Type "c" Sleep 2s
Type "q"
Sleep 300ms
