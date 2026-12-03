# ravenrs-macos-quit

Lets a RavenRS app answer when macOS asks it to quit: Cmd+Q, Quit in the app's menu or in the
Dock, and the end of the session. winit 0.30 does not answer, so AppKit ends the process without
asking anyone. Off macOS it does nothing.

It holds one of the two `unsafe` calls of the workspace, and should go away once RavenRS moves to
a winit that tells an app it was asked to quit.
