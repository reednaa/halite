# Run from the repo root after cargo build --release --locked.
# This starts real CPU/Metal mining with public sample bytecode.
Output target/halite-demo.gif
Output target/halite-demo.mp4

Set Shell bash
Set FontFamily "Menlo"
Set FontSize 18
Set Width 1400
Set Height 860
Set Padding 20
Set Framerate 25
Set Theme { "background": "#0f151e", "foreground": "#e3edf5" }

# Keep shell startup and Metal compilation out of the recording.
# The 60-second limit bounds the search even if a keypress is missed.
Hide
Type@1ms "unset NO_COLOR; ./target/release/halite --init-code 0x60006000f3 --start 0 --most-zeros --seconds 60 --curve-style braille; echo HALITE_'DONE'"
Enter
Wait+Screen@30s /SESSION ODDS/
Wait+Screen /verified/
Sleep 1s
Show

# 45 seconds on screen. Leave each chart visible long enough to read.
Sleep 10s
Type@1ms "c"
Sleep 9s
Type@1ms "r"
Sleep 10s
Type@1ms "r"
Sleep 8s
Type@1ms "c"
Sleep 8s

# Finish submitted batches off camera.
Hide
Type "q"
Wait+Screen /HALITE_DONE/
