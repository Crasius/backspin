# Windows host

This project runs on Windows. Agents and project scripts use one shell: Git Bash (POSIX sh). Each rule names its reason.

## Shell
- **POSIX sh only.** Every command and script is POSIX sh in Git Bash: `&&`, `2>/dev/null`, heredocs, `$X`. Why: the project scripts are `sh`, and one dialect runs the same on Linux CI and macOS.
- **`bash` means Git Bash.** Outside Git Bash, `bash` can resolve to WSL (`System32`) or a Store alias (`WindowsApps`); `where bash` shows which. Then Git Bash is called by its full path. Why: WSL cannot open the Windows checkout paths, and its missing tools look like missing project tools.
- **No wait loops that start processes.** Never wait with `until ...; do sleep N; done` or any loop that starts a process per round. A background job is awaited through its completion notification, a log line through the harness monitor; shell builtins and one `awk` replace a chain of tools. Why: on Git for Windows hosts with git-for-windows#6471, every Git Bash process start leaks kernel memory; a polling loop grows it by gigabytes per day.
- **Backspin's Windows tools stay PowerShell.** `scripts/ship.ps1`, `start-background.ps1`, `hidden-start.ps1`, `capture-window.ps1`, `game-impact.ps1`, `set-version.ps1` and `affected.ps1` drive Windows processes, windows and PresentMon; each runs as `pwsh -NoProfile -File scripts/<name>.ps1`. Every other script is sh.

## Files and paths
- **File tools, not shell reads.** Files are read, searched and edited with the harness file tools, not with `cat`, `head`, `sed -n`, `grep`, `find` or `sed -i`. Why: each shell call starts a new shell process, which is slow on Windows, and a recursive shell search walks ignored folders such as `node_modules`. The shell is for builds, tests, git and real pipelines.
- **Absolute paths.** Agent shells reset the working directory between calls. A `cd` in one call binds neither the next call nor the file tools. Every path is given in full.
- **No path rewriting.** Git Bash turns an argument that starts with `/` into a Windows path: `/api/items` becomes `C:/Program Files/Git/api/items`. Native Windows tools and slash-leading arguments get `MSYS_NO_PATHCONV=1`, or the payload comes from a file.
- **No `:` in file names.** On NTFS, `name: title.md` creates an empty file with a hidden data stream. A file name built from a title has `:` mapped to `_`.
- **Junctions when symlinks need admin rights.** Creating a symlink on Windows needs admin rights or developer mode, and Git Bash `ln -s` copies instead. Folder links are junctions: `MSYS_NO_PATHCONV=1 cmd /c mklink /J <link> <folder>` with Windows paths (`cygpath -w`). A junction links local folders only.

## Command-line length
- Long text goes in one call, unsplit. If a shell rejects it (`ENAMETOOLONG`, `os error 206`: 32,767 characters per command line), use the file tool.
- Git Bash silently cuts a native caller's `bash -c` near 8,000 characters. Pipe to `bash -s`.

## Hooks
- Hooks run through `sh`. Git's `bin` folder (for example `C:\Program Files\Git\bin`) must be on PATH for the harness process. Why: without it, every hook call fails before the hook runs.

## Line endings
- `.gitattributes` sets the line endings: LF for text, CRLF for `.ps1`, `.cmd` and `.bat`. `core.autocrlf` decides nothing.
- Code normalizes CRLF to LF before it matches text. Why: Windows tools write CRLF, and an anchor with `\n` then finds nothing.
- Python writes files with `open(path, "w", encoding="utf-8", newline="\n")`, and a script that prints non-ASCII text (game and player names often are) runs with `python -X utf8`.

## Processes and ports
- Dev servers start with a strict port option, and a probe targets only a listener of its own checkout. Never stop another session's server.
- Identify any process holding a file before cleanup. Stop only your own processes.
- A running `Backspin.exe` or `Backspin Recorder.exe` locks its file, so a copy to `dist/` fails while it runs; `scripts/ship.ps1 -Stop` stops and restarts them (rule `crates`, Ship).
- A test binary that hangs keeps `target/` locked for the next build. It is stopped by process ID, not by name: another worktree may run its own tests.
- On a machine with several adapters (an iGPU next to the discrete card, virtual display adapters), "the default adapter" is not the game's GPU. Code and probes pick the adapter by LUID (rule `pipeline`, PL-06).
- **Keep detached helpers independent of job teardown.** Detached helpers started from a managed runner must survive parent job teardown; when `CREATE_BREAKAWAY_FROM_JOB` is disallowed, launch outside the job via WMI `Win32_Process.Create` and verify the child runs outside the job (`in_job=false`) with the expected executable path.
- **Stay within session GDI limits.** Automated browsers must never exhaust Windows' per-session GDI/USER object limits or destabilize `explorer.exe`; prefer lightweight headless Chromium builds over heavy Edge instances.
- **Keep background PTY shells silent.** Background agent terminals must never steal focus or flash console windows on the desktop; enable the bundled ConPTY DLL when the PTY backend exposes it (such as `useConptyDll: true`).
