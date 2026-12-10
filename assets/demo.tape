# The terminal session shown in README.md and on the site's home page.
# Re-record on Linux (WSL) from the repository root:
#
#   vhs assets/demo.tape
#
# It writes assets/demo.gif (README) and assets/demo.webm (site).

Output assets/demo.gif
Output assets/demo.webm

Set Shell "bash"
Set FontSize 26
Set Width 1200
Set Height 680
Set Padding 24
Set Theme "Dracula"
Set TypingSpeed 60ms

# Start from an empty directory, out of sight.
Hide
Type "cd $(mktemp -d) && export PS1='$ ' && clear"
Enter
Show

Type "cuno new hello"
Enter
Sleep 1.5s

Type "cd hello"
Enter
Sleep 500ms

Type "cuno build"
Enter
Sleep 4s

Type "cuno test"
Enter
Sleep 4s

Type "cuno run"
Enter
Sleep 4s
