Build me a player lab: an interactive artifact in which I tune the live-music animation of my music player until I am proud of it. Work in the order below. Don't plan before the research and my answers, and don't build before I approve the plan. Write to me in simple words; I am not a programmer.

# What this is about

`shoji-bar-4` (`~/.config/shoji-bar-4`, Rust) is my own desktop bar. When music plays, its player opens as an island of dark frosted glass with cover, title, progress and three controls. Behind them, lights in the colors of the cover move with the music. It is almost right, but describing changes in words takes too many rounds. I want to see several kinds of animation, move sliders, and hand back exact values.

# 1. Read what is there

Only read. Don't change the bar in this session unless I ask.

- `src/shaders/aura.wgsl` and `src/aura.rs`: the lights, how they pulse, and how colors are taken from the cover
- `src/spectrum.rs`: the sound as 4 bands (45-180, 180-650, 650-2600, 2600-9000 Hz), about 60 times a second
- `src/media_panel.rs`: the layout and size of the player
- `src/shell_layer.rs`, `src/liquid.rs` and section 1.6 of `~/dotfiles/shojiwm-reform.md`: the glass

Take the values from the code, not from this text. As of 23 December 2026 there are 5 lights that each live 11 to 18 seconds, radius 0.60 to 0.76 of the height, growing 10% with the beat, brightness 0.52 plus 0.40 with the beat, drawn 30 times a second. This look is the preset "Now".

# 2. What I like and don't like

I tried these and rejected them:

- circles or blobs you can see as shapes
- stripes or bands across the island
- very saturated colors
- lights that rush around, and also lights that stay in one place
- a strong pulse, and also one I can't see

What I want: real lights seen from behind frosted glass. Wide and soft, no visible edge. They drift, go out and come back somewhere else. They pulse with the music: noticeable but subtle. The colors come from the cover, white text stays easy to read, and nothing moves while the music is paused.

# 3. Research online, in depth

Use many searches and open the actual pages and source code. Keep a link for everything you rely on, and say what you could not confirm. Find out:

- How Apple Music's animated background works, and open versions of it (blurred and twisted cover, mesh gradients)
- Other players and visualizers: Spotify, YouTube Music, Android's media player, Plasma and GNOME extensions, projectM/Milkdrop, Wallpaper Engine, cava, well-known shaders
- Techniques: mesh gradients, metaballs, domain-warped noise, fluid simulation, aurora and caustics, light through frosted glass, large blurs that are cheap, dithering against color bands, mixing colors in OKLab
- Music: finding beats and onsets, tempo, loudness as we hear it, separate attack and release, how to make a pulse feel on time, what to do in quiet or very loud songs
- WebGPU or WebGL2 for the artifact, and what an artifact is allowed to do
- What each technique costs on a laptop's built-in graphics at 4K

Then show me a short comparison: what each kind looks like, how well it fits part 2, how heavy it is, and links.

# 4. Ask me

Ask in a few rounds, with pictures or small sketches where they help. At least:

- which kinds of animation go into the lab, with your recommendation first
- which YouTube songs to test with (I will send links; ask for a calm one, one with strong bass, one with voice and one that changes a lot)
- which parts of the sound should do what
- what matters most if looks and low graphics use conflict

# 5. Plan, then build

**Music.** A web page can't listen to a YouTube video, so don't promise that. Suggested way, unless you find a better one: while I play a song, a small tool uses the bar's own sound analysis and saves only its 4 numbers per moment. The lab replays those numbers in time with the video, which I start myself, with a slider to line the two up. Don't download or store the audio. Also include a few made-up rhythms, so that the lab works without any song.

**The lab.**

- The player in its real size and layout on dark glass, over a bright and a dark wallpaper, with several made-up covers: colorful, nearly grey, one single color, very dark, very bright
- Presets first: "Now" and the best of each kind
- A few main sliders: pulse, blur, size, speed, color strength, number of lights
- An "Advanced" part with everything else: the share of each sound band, attack and release, life and drift, brightness, dimming behind text, color mixing, grain, frames per second
- Two versions side by side with the same song at the same moment, and a blind mode that hides which is which
- Buttons for pause, next song and closed/open, because the changes between them count too
- The time each picture takes, and a warning when a setting is heavy
- Undo, save and name my own presets
- "Copy settings": one block of text with all values, which I paste to you

**It has to work in the bar.** Write the animations in WGSL with the same inputs as `aura.wgsl`, or say clearly what differs. Stay near today's cost: the open player adds about 9 points of graphics use on this laptop. Measure the bar with `drm-engine-gfx` in `/proc/PID/fdinfo`, because `gpu_busy_percent` is unreliable here.

**Check it yourself first.** Open the artifact, compare "Now" with a picture of the real player, try every slider at both ends, and fix what looks like circles, stripes or flicker before you show me.

Done means: I can pick a look, tune it, copy the settings, and those settings give the same picture in the bar.
