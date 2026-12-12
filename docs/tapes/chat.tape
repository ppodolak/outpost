# Chat in the demo: browse channels, read a thread, write with completion, react.
# Regenerate from the repo root: vhs docs/tapes/chat.tape
Output docs/assets/chat.gif
Require outpost

Set Shell "bash"
Set FontSize 15
Set Width 1200
Set Height 680
Set Padding 16
Set Theme "Catppuccin Mocha"
Set TypingSpeed 70ms
Set WindowBar Colorful

Hide
# A throwaway home: no saved drafts or cache from earlier runs.
Type "export HOME=$(mktemp -d) && clear" Enter
Type "OUTPOST_IMAGES=blocks outpost --demo" Enter
Sleep 1.5s
Show

Sleep 1.5s
Type "h" Sleep 600ms
Type "j" Sleep 500ms
Type "j" Sleep 500ms
Type "k" Sleep 500ms
Type "k" Sleep 500ms
Enter Sleep 1.5s
Type "k" Sleep 400ms
Type "k" Sleep 400ms
Type "k" Sleep 400ms
Type "k" Sleep 400ms
Type "k" Sleep 900ms
Enter Sleep 2s
Escape Sleep 800ms
Type "G" Sleep 600ms
Type "+" Sleep 900ms
Type "l" Sleep 300ms
Type "l" Sleep 300ms
Enter Sleep 1s
Type "i" Sleep 400ms
Type "nice work @kas" Sleep 300ms
Tab Sleep 400ms
Type "that's a big drop :tad" Sleep 300ms
Tab Sleep 600ms
Enter Sleep 2s
Escape Sleep 500ms
Ctrl+K Sleep 700ms
Type "anna" Sleep 900ms
Enter Sleep 2.5s
Type "q"
Sleep 300ms
