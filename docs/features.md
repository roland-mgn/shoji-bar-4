# Features

## Bar

Floating islands along the top, left or right. **Settings → Bar position** moves the bar immediately.

- **Overview button**: opens ShojiWM's overview of the workspaces, on a Material Shape that morphs (Cookie4 → Cookie9 → Circle). The launcher opens from the dock or by key.
- **Workspaces**: a marker that stretches as it moves, its leading edge on a fast spring and its trailing edge on a slow one. The mouse wheel switches workspaces too. When workspaces come and go, their places open and close and the island follows along the bar.
- **Active window**: on the top bar, its icon and title. A new window, or a new title, comes up from below as the last one goes up, and the island follows its width on a spring, however fast they change. A title wider than the island for the moment fades out at its edge. A few characters changing in one place (a spinner like Claude Code's, a counter, a clock) change where they are, without the title coming up again. A vertical bar shows the application icon only.
- **Clock**: the digits roll as they change, and hovering changes Roboto Flex's weight. A vertical bar stacks hours, minutes and optional seconds, with AM/PM for 12-hour time; the date stays on the top bar.
- **Now playing** (a dancing equalizer): a click opens the player under the top bar or beside a vertical bar. The vertical island omits the title.
  - **Middle click**: once pauses or plays, twice goes to the next song, three times to the previous one. A pause comes a third of a second later, as it waits for a second click.
  - **Right click**, or two fingers on a touchpad: mutes the player or lets it be heard again. While it is muted, a crossed out speaker is in the equalizer's place, also if something else muted it. Held down, it opens the menu. Only this player's sound is muted, not the other tabs of the browser, but the system remembers the mute for the whole app, so its next sounds can begin muted.
  - A browser tab with a sound but no player is muted the same way. A middle click does nothing there.
- **Notification bell**: opens the [notification center](#notification-center). A dot on it means something came that the notification center hasn't shown yet.
- **Tray**, network, Bluetooth, volume and battery. A click on network, Bluetooth, volume and battery opens the [Control Center](#control-center). Tray menus open beside a vertical bar. Tray icons are resolved from absolute files, application-provided icon directories or the desktop icon theme, with supplied pixmaps and title initials as fallbacks.

## Live Activities

What goes on now, as pills in the bar: players, AI assistants, cargo builds, the stopwatch of the clock app, downloads and updates, the microphone, camera and screen in use, and the NVIDIA card while it is awake.

- **Pills** are all the same size. Only the one for microphone, camera and screen is shorter for one of them and longer for all three. A pill grows for four seconds when it has news, and says what it is.
- **Several in one pill**: when more than one session or download is in it, their edges show below. A middle click brings the next one to the front, where it stays until another one asks for something, fails or finishes.
- **A click** opens the pill's island, a drop of dark glass that comes out of it. It closes by:
  - its handle, the line at its end, which gets longer under the pointer and can be clicked or pulled,
  - two fingers up on a touchpad, which it follows,
  - a click anywhere else, or Escape.
- **Two fingers sideways** go to the island of the next pill, starting over after the last. A third of the way or a quick flick is enough; otherwise it goes back.
- **The light behind a player** moves with the music. On the power saver profile it stands still, unless the charger is plugged in.
- **What is finished** stays for 20 seconds, or, once its island was opened, until four seconds after that is closed.
  - **Downloads and copies**: Open (Run for programs) and Show in folder. The file can also be dragged from the island to where it should go, which copies it. A download shows up when it is finished, however quick it was.
  - **Cargo**: Run opens the program in a terminal in the project's folder, and Show in folder is where it was built. For this bar itself it is Restart the bar.
- **Stopwatch**: the time of the [clock app](https://github.com/roland-mgn/shojiwm-clock)'s stopwatch while it runs, also with its window closed, with the drop that goes round the dial once a minute. A lap opens the pill for a moment. A click on the island goes to the app, or opens it. The pill leaves when the stopwatch is stopped.
- **NVIDIA card**: how long it has been awake. Its island shows the load of the last minute, the memory in a piece for each GB and whose it is, power, heat and clock speed. A click on a program goes to its window, and the cross quits it.
  - The dragon sleeps while there is nothing to do. The graph beside it is the load, with the newest second at the dot. When the card slows itself down, because of heat or its power limit, the line turns orange and the dragon stands in flames.
  - Looking doesn't keep the card awake for long: when no program uses it, the bar stops asking after ten seconds.

## Dock

The icon under the pointer lifts a little and shows its name.

- It stays hidden below the bottom of the screen. Moving the pointer to the bottom edge brings it up, and it goes down a moment after the pointer leaves. Windows can use the whole height of the screen.
- Pinned apps come first, then a divider, then the other open apps.
- An app that is starting bounces until its window appears.
- Dots underneath show how many windows an app has and which one is focused.
- Right-click menu: new window, desktop actions, pin, close.

## Control Center

It opens from the network, Bluetooth, volume and battery pill (`Super+C` with ShojiWM's default config).

- **Tiles**: Internet, Bluetooth, Theme, Power mode, Microphone and Display, in pairs. They round off and change color when on.
- **Sliders** for volume and brightness.
  - The volume's page has a slider and a mute button for each app that plays.
- **Power menu**: Lock, Sleep, Log out, Restart, Shut down.
  - Log out (`shoji_wm --quit`), Restart and Shut down ask first, in a dialog in the middle of the screen over a blurred veil like the launcher's.
  - The dialog's icon shape spins in, and turns into a sun while the pointer is on the action button.
  - Cancel, Escape or a click outside closes it without doing anything.
- **Battery card**:
  - A filling battery picture and rolling numbers.
  - The time until empty or full, and the clock time it will be.
  - A state pill (charging, on battery, full, not charging), power draw, health and charge cycles.
  - Light flows through the battery while it charges.
- **Settings page**, behind the gear (or the user picture):
  - **User picture**: a copy of the one you pick is kept in `$XDG_STATE_HOME/shoji-bar-4/`. Without one, `~/.face.icon`, `~/.face` or AccountsService's picture is used. Picking one needs zenity.
  - **Style and color**: wallpaper, seed color, scheme variant, and light, auto or dark.
  - **Clock**: 24-hour time and seconds.

## Calendar

- A large clock that rolls down to the seconds.
- The month, from Monday, six weeks of it, with the days of the months around it faint. Today stands on a cookie that turns under the pointer.
  - ‹ and ›, or the mouse wheel, go through the months, which slide over; the month's name goes back to this one.
- Wavy rings for CPU, memory and temperature.

## Launcher

- It opens in the middle of the screen, its items coming in one after another.
- The grid rearranges itself (FLIP) as you search.
- Arrow keys, Enter and Escape work.

## Player

It opens under the top bar's now-playing island, or beside it on a vertical bar.

- A card on a base in the theme's colors, like the other panels. The album art fills the card, darkened so the text stays readable. When the track changes, the art and the title change over.
- Covers can come from local file URLs or HTTP/HTTPS URLs, including redirects. Network covers load in the background (up to 10 MiB, with a 10-second timeout); unavailable covers keep the music-note placeholder. A late download cannot replace a newer track's cover. The last cover is kept, so opening the panel again shows it at once.
- **Wavy seek bar**: a click seeks there, and a drag seeks to where you let go. A handle appears at the end while the pointer is on it.
- Elapsed time and length, and previous, play or pause (a large button that rounds off while playing), and next.

## Clipboard history

What cliphist remembers, newest first, in the middle of the screen.

- **Entries**: text shows an icon (text, link or path) and its first two lines; images show a thumbnail and their size.
- **Search** narrows the list; `png` or `image` finds images.
- **Choosing**: ↑↓ (and PageUp, PageDown) move a highlight that stretches as it goes, and the list springs to keep it in view.
- **Copying**: Enter or a click puts the entry back on the clipboard and closes the list.
- **Forgetting**: Delete (Shift+Delete while searching) or × forgets an entry; its row closes and the ones below move up.
- **Opening**: the rows drop in one after another.
- **Requirement**: cliphist has to be recording, with `wl-paste --watch cliphist store`. ShojiWM's default config starts that.

## Screen sharing

When an app asks to record the screen or a window (OBS, a browser's screen share, a screenshot tool), a dialog in the middle of the screen asks what to share.

- **Look**: who is asking, then the screens (name, resolution and refresh rate) and the windows (title and app), each row lighting up under the pointer. When the app asked for windows only, the windows come first.
- **Thumbnails**: each row shows a live picture of the screen or window, taken again about once a second while it changes, with the app's icon in a window's corner. They come through `ext-image-copy-capture-v1`; until a picture comes, or when the compositor can't take one (or an older ShojiWM gives no window identifiers), the icon stands in.
- **Choosing**: a click shares it. Escape, Cancel or a click outside turns the request down.
- **The app giving up** closes the dialog.
- **How it is asked**: ShojiWM's portal asks the config, and the default config asks `shoji-bar-4 pick-source` (see [Usage](usage.md#commands)). Without the shell running, the portal asks with its own window.

## Lock screen

It covers every screen with `ext-session-lock`.

- **Look**: a veil over the wallpaper, a large rolling clock and the date, the user picture and name, and the password field. Everything comes in one after another.
- **Typing**: each character adds a Material shape (cookie, clover, flower, ...) that bounces into place. While Enter checks the password, the shapes turn into a loading indicator.
- **Wrong password**: the field shakes and turns red, and says why. When faillock locks the account for a while, PAM's own message is shown.
- **Right password**: everything grows as it fades, the veil lifts, and the desktop with the same wallpaper is back.
- **Keys**: Escape or Ctrl+U clears the field, and Backspace removes one character.
- **Checking**: the password goes to PAM (the `login` service, `pam_authenticate` only) on a thread of its own.
- **When it locks**: on `shoji-bar-4 msg lock`, on logind's Lock (`loginctl lock-session`, or Lock in the Control Center's power menu), and before sleep. Nothing outside the lock screen can unlock it.
- **If the shell dies while locked**: ShojiWM stays locked. Start another locker (`swaylock`, ...) in the same session from a TTY; it takes over the lock and can unlock it.
- **faillock**: with Arch's default settings, three wrong passwords in 15 minutes lock the account for 10 minutes, even against the right one.

## Notifications

They work when the shell can become the notification daemon.

- Cards slide in at the top right on a spring.
- The history stays in the notification center.
  - **Chats that show only their latest message** (WhatsApp in Whatsie, Discord in Vesktop): the earlier messages stay in the history too, until the chat is read.

## Notification center

It opens under the bell on the bar (beside it on a vertical bar), or with `Super+N`.

- **The bell**:
  - **Dot**: shown when something came that the notification center hasn't shown yet, even while not to be disturbed. It turns red when one of those is urgent.
  - **Clearing the dot**: opening the notification center clears it. Closing those notifications from their pop-ups (×) does too.
  - **Do not disturb**: while it is on, the bell is crossed out.
  - **Clicks**: a middle click turns Do not disturb on or off. A right click asks whether to clear them all, with a ✓ to do it.
  - **Another program showing notifications**: the bell is dimmed, and the panel says so.
- **Do not disturb**: a switch at the top. While it is on, only urgent notifications pop up.
- **By app**:
  - An app with one notification shows its card.
  - An app with more shows them as a stack, the newest on top and the next ones peeking out under it. A click fans the stack out, and the chevron gathers it again. × clears that app's notifications.
  - Stacks are gathered again each time the panel opens.
- **What's new**: the notifications that hadn't been seen when it opened, and those that come while it's open, have an edge in the primary color for that time.
- **Pop-ups**: while it is open, the pop-ups go away and new ones come only into the list.
- **Size**: it grows with what is in it, up to three quarters of the screen's height, and then scrolls.

## OSD

When the volume or the brightness changes, a pill shows above the dock.

## Theme

- The scheme is made from a seed color with Material You's HCT. The seed can also come from the wallpaper.
- Variants: Tonal, Vibrant, Expressive, Fidelity, Neutral and Mono.
- A new scheme is moved to on a spring, everywhere at once.

## Wallpaper

A new wallpaper crossfades in, settling back from a slight zoom.
