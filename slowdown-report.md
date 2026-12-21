# Why the PC is slow and the RAM is almost full

Measured 19 Dec 2026, 19:52–19:55, about 1 hour after boot. Nothing on the system was changed.

## Summary

1. **Slowness, most likely cause:** the laptop is in **power-saver** mode while plugged in, driving a 4K monitor.
2. **RAM:** the open apps really do use it. Zen Browser is the largest by far, and about 3.5 GB is graphics memory, which most task managers don't show per app.
3. **RAM is tight but was not causing stalls** when measured: 3.1–3.4 GB was still available, and memory pressure was about 0.

## 1. Slowness

| Check | Measured |
|---|---|
| Power profile | `power-saver` / `quiet`, CPU preference `power` (the lowest) |
| Charger | Plugged in, battery 79% |
| CPU clock | 1.5–2.4 GHz on average, never above 2.4 (it boosts to about 5.0 in performance mode) |
| CPU load | About 10–20% in total, so no process is hogging it |
| Integrated GPU | 63–80% busy, sometimes at only 1.0–1.6 GHz of 2.7 |
| Display | 3840×2160 external monitor, laptop screen off |

The profile went to performance at 18:50:01, then **back to quiet at 18:57:56**, and stayed there.
`asusd` is configured to use Performance on AC and Quiet on battery, so it should not be quiet now.
The log doesn't say what made the switch. It could be a brief unplug, or the power tile in Quick Settings.

**Update:** the profile was later found back on performance, before the fix was applied by hand. CPU peaks rose from 2.4 GHz to 4.1–5.0 GHz. Whether the desktop feels faster still needs your judgement.

## 2. Where the RAM goes

Total: 14.8 GB usable. "In RAM" counts shared memory once. "Swapped" is the size before compression.
Graphics memory on this integrated GPU is taken from normal RAM.

| App | In RAM | Swapped | Graphics memory |
|---|---|---|---|
| Zen Browser (about 20 processes) | ~3.7 GB | ~1.1 GB | ~0.76 GB |
| Claude desktop, 2 sessions running | ~1.0 GB | ~0.2 GB | ~0.25 GB |
| Whatsie (WhatsApp) | ~0.7 GB | ~0.25 GB | ~0.2 GB |
| Vesktop (Discord) | ~0.4 GB | ~0.2 GB | ~0.2 GB |
| shoji_wm (compositor) | ~0.17 GB | ~0.08 GB | **~1.3 GB** |
| shoji-bar-4 | ~0.09 GB | 0 | **~0.7 GB** |

The graphics figures overlap, because apps share window buffers with the compositor. Don't add them up; the real total was 3.1–3.6 GB.

- **Zen:** one tab process uses 625 MB, and three more use about 500 MB each.
- **Four of these apps are browsers inside:** Zen, Claude, Vesktop and Whatsie each load their own web engine.
- **shoji-bar-4:** 0.7 GB is a lot for a bar. It stayed at 711 MB for 45 seconds, so there is no sign of a fast leak. A slow one is not ruled out.
- **shoji_wm:** went from 1243 to 1301 MB in the same 45 seconds. That is too short to call a leak.

## 3. Constant background work

- **Whatsie:** 53% of one core in the sample, plus 17% for its page. Its average since boot is much lower, so this comes in bursts.
- **shoji_wm:** 25% of one core. It has used 11 CPU minutes in one hour.
- **Zen extensions:** 14% of one core and about 250 MB, for the extensions alone.

## 4. Ruled out

- **Disk:** the system reports about 50% "I/O pressure", but the SSD was busy for only about 50 ms in 10 seconds. The likely source is the Ghostty terminal, whose idle waiting is counted as I/O. 341 GB is free.
- **Swap:** 2.2 GB is in compressed RAM and takes only 0.67 GB. This is normal on CachyOS.
- **Heat and crashes:** sensors read 38–59 °C, with no out-of-memory kills and no failed services.

## How to fix it, in order

1. **Switch to performance.** Try this first, and see whether the desktop feels faster:

       powerprofilesctl set performance

   Use `balanced` if the fans get too loud. If it returns to quiet while plugged in, the cause is the automatic switching.

2. **Cut down Zen.** Open `about:processes`, sort by memory, and close the heaviest tabs. Then disable extensions you don't need. This can free the most RAM, probably 1–2 GB.

3. **Close Whatsie and Vesktop when not in use.** That frees roughly 1 GB. Opening them as Zen tabs instead avoids two extra web engines.

4. **Restart shoji-bar-4** and compare its graphics memory right after starting and an hour later. If it climbs, it has a leak worth fixing in this repo.

5. **Add RAM if you always work like this.** 16 GB is tight for this set of apps at 4K. Check first that your laptop model has a free or replaceable slot.

Avoid "RAM cleaner" tools and turning swap off. Both would make this worse.
