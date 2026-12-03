# Reference session: the true time

Run `full-s7-20261202-185629`, seed 7, profile `full`, macOS 27.2.1.

The script held the Mac for 2:10:51 in 52 segments and typed 36 prompts; it ended with `done`. A person was present for 2:00:21 and absent for 0:09:43 (0:05:43 away, 0:04:00 locked). The remaining 0:00:47 is the time the script spent switching, which belongs to nobody.

## Per chat

A chat gets the person's time while it is the front window and the person is there: the script moves the pointer at least every 20 s, so the last input is never older than the 120 s idle limit. After the last input of an absent person, the first 120 s still count as present, as the agent's sampler counts them.

| chat | tool        | person's time | in front, nobody there | visits |
| ---- | ----------- | ------------: | ---------------------: | -----: |
| cc-1 | claude-code |         24:30 |                   0:00 |     13 |
| cc-2 | claude-code |         51:39 |                   8:10 |     15 |
| cx-1 | codex       |         14:54 |                   0:44 |      7 |
| ca-1 | claude-app  |         15:34 |                   0:00 |      6 |

## Per application

| application in front | person present | in front, nobody there |
| -------------------- | -------------: | ---------------------: |
| Chrome               |          13:43 |                   0:49 |
| Claude app           |          15:34 |                   0:00 |
| Terminal             |          91:03 |                   8:54 |

Chrome, and everything that is no chat, is no chat's time.

## The scenes the story's acceptance asks for

| scene      | front  | person  |  time |
| ---------- | ------ | ------- | ----: |
| agent-away | cc-1   | present |  1:55 |
| agent-away | cc-2   | present | 15:00 |
| away       | cc-2   | away    |  2:21 |
| away       | cc-2   | locked  |  4:00 |
| away       | cc-2   | present |  2:20 |
| chrome     | chrome | present |  5:00 |
| claude-app | ca-1   | present |  8:00 |
| mix        | ca-1   | present |  7:34 |
| mix        | cc-1   | present | 12:35 |
| mix        | cc-2   | away    |  1:49 |
| mix        | cc-2   | present | 24:19 |
| mix        | chrome | away    |  0:49 |
| mix        | chrome | present |  8:43 |
| mix        | cx-1   | away    |  0:44 |
| mix        | cx-1   | present | 14:54 |
| turns      | cc-1   | present | 10:00 |
| turns      | cc-2   | present | 10:00 |

## Readings

At 204 random moments the script kept a screenshot, the text of the front window read through Accessibility, and the front application with its window title. They are in the run's folder and nowhere else: this record holds only their sizes and times. The mean gap between two readings was 0:39 (minutes:seconds); 204 screenshots and 204 window texts were kept.

| application in front           | readings | screenshots | window texts |
| ------------------------------ | -------: | ----------: | -----------: |
| com.anthropic.claudefordesktop |       26 |          26 |           26 |
| com.apple.Terminal             |      153 |         153 |          153 |
| com.google.Chrome              |       25 |          25 |           25 |
