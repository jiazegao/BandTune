<img src="docs/icon.png" width="96" alt="">

# BandTune 随环听

[中文说明](README.zh-CN.md)

BandTune is a music player for the Xiaomi Smart Band 10 NFC. Your songs are stored on the band,
and it plays them over Bluetooth straight to your headphones. No phone has to be nearby.

![The library, its songs, the player, one song, the time and the sound](docs/pages-en.png)

It is a module for [Canopus](https://github.com/AstralSightStudios/Canopus), which adds native
apps to Xiaomi's bands. Songs get onto the band with a plugin for [AstroBox](https://astrobox.online),
which is in this repository, too.

BandTune has nothing to do with Xiaomi or Apple. Use it at your own risk.

## What it does

- Plays MP3 files in the highest quality that is usual with Bluetooth's standard codec (SBC with
  bitpool 53), and lowers it by itself if the radio cannot keep up
- Shows all songs in a library, with covers, artists and four playlists: Liked and three more.
  Each list has a play order of its own: in order, repeat all, repeat one or shuffle
- Goes back and forward by 10 seconds, and has a sleep timer
- Obeys the buttons of the headphones, and changes their volume
- Connects to headphones it knows as soon as you press play
- Remembers the song, the place in it and all settings, also after a restart or an update
- Takes new songs from AstroBox and deletes old ones, even while music plays
- Lets you fill and sort playlists, set up the sound and choose headphones in AstroBox as well
- Speaks English and Chinese, whichever the band is set to

## What you need

| | |
|---|---|
| Band | Xiaomi Smart Band 10 NFC with firmware **3.1.33**. BandTune does not start on any other firmware. The Band 10 without NFC has exactly the same firmware, so it should work there as well, but nobody has tried that yet. |
| Canopus | 2.1.1 or newer, a watch face in AstroBox's store. On the band it says v0.2.1. |
| AstroBox | 2.2.6 or newer |
| Headphones | Tested with AirPods Pro 2. Others should work if they take SBC with 44.1 kHz in stereo, which nearly all do. |
| Songs | MP3 with 44.1 kHz and two channels, which is what most music files have |

### Other bands

The package also holds a build for each of these. All of them ran in an emulator with the band's own
firmware: every page, pairing, music, songs from AstroBox, restarts and the battery saver. **Nobody has
tried them on a real band yet.** How the radio, the screen and the battery behave there, only a real
band can tell.

| Band | Firmware |
|---|---|
| Xiaomi Smart Band 11 and 11 NFC | **4.100.179** or **4.100.211** |
| Xiaomi Smart Band 10 Pro | **3.101.043** |
| Xiaomi Smart Band 9 Pro | **3.1.190** |

These are the firmwares for China that Canopus supports as well. On any other firmware BandTune does
not start.

## Install it

1. Install Canopus in AstroBox. On the band, go to the **Canopus** watch face and tap
   **Install Canopus**.
2. Install BandTune and the BandTune plugin in AstroBox.
3. On the band, open the app list, then **More**, **Canopus Manager**, **Modules** and **bandtune**.
   Tap **Enable**, and after that **Activate Now**.
4. BandTune is now in the app list under **More**. The first time, tap a song and then
   **Not connected**, put your headphones in pairing mode and tap **Search**.

**After every restart of the band**, go to the Canopus watch face and tap **Install Canopus** once.
BandTune comes back by itself.

## Send songs

Open the BandTune plugin in AstroBox and press **Add a song**. The songs are sent one after the other
and appear in the library. Ticked songs can be deleted there, many at once.

Sending is fastest while the band's screen is off and no music plays. Otherwise it is slowed down on
purpose, so that neither the music nor the screen stutters.

## Set it up from AstroBox

The plugin has three more pages. Every click counts at once, and the band shows the same.

- **Playlists:** tick the songs that belong to a list, sort them, and choose the play order. A list
  that plays follows at once.
- **Audio:** volume, quality, joint stereo, kept ready, and the sleep timer.
- **Headphones:** the ones that the band is paired with. Connect, disconnect, unpair, or search for
  new ones.

They follow the band for a minute after your last click, and then leave it alone to save its battery.

## Good to know

- **Only one module can play over Bluetooth.** If another one is active, BandTune leaves everything
  alone and asks you to restart the band.
- **AirPods need "Kept ready" at 0 s**, which is the default. With more, AirPods Pro 2 fall silent
  until you set it back, pause and press play.
- **"Joint stereo"** can sound better at a lower quality. It makes little difference at 53.
- **Battery:** an hour of music took 4 to 6 percent in two tests on a real band.
- **The numbers on the info page** tell how the music gets to the headphones: gaps, delays and what
  caused them. They help if something does not sound right.

## What it changes on the band

After a restart there is only BandTune's icon in the app list, until you open the app, or one of the
pages Playlists, Audio and Headphones in the plugin. From then on it changes the following, in memory
only. A restart of the band undoes all of it.

- **Pairing:** the firmware turns away every device but your phone. BandTune accepts the headphones
  that you chose, and passes everything else on to the firmware.
- **Incoming Bluetooth data** passes through BandTune. It takes out one option that some headphones
  send and the firmware does not understand, and leaves everything else as it is.
- **Two more Bluetooth services:** the band presents itself as a music source that can be controlled.
- **Touch chip:** if it does not answer, the firmware waits for a second, and everything stands still.
  With BandTune the wait ends after 20 milliseconds, and the firmware asks again.
- **Order of the tasks:** while headphones are connected, Bluetooth goes before drawing and before
  the connection to the phone.

On the storage it has two folders: `/data/band_player` with your songs, playlists and settings, and
`/data/canopus/m.bandtune` with its icons. The firmware itself is never changed.

## Update and remove it

Install a new version over the old one and restart the band. Songs, playlists and settings stay.

To remove it with everything that belongs to it:

1. In BandTune, open **Info** at the end of the library, and tap **Delete all** twice. This deletes the
   songs, playlists, settings and icons, and unpairs the headphones. Songs that came with a watch face
   ("song pack") go with that watch face.
2. In Canopus Manager, open **Modules** and **bandtune**, and tap **Remove**.
3. Restart the band.

## Build it

These versions are the ones it was built and tested with:

| | |
|---|---|
| Rust | 1.101.0, chosen by [rust-toolchain.toml](rust-toolchain.toml) |
| clang, ld.lld | 18 |
| Canopus | commit `cc4eb43b`, with its command line tool 0.2.1 |

Canopus has to lie next to this folder:

```sh
git clone https://github.com/AstralSightStudios/Canopus
git -C Canopus checkout cc4eb43b
cargo install --path Canopus/cli/canopus
git clone https://github.com/jiazegao/BandTune
cd BandTune
```

| | |
|---|---|
| `canopus package --build` | builds the module: `dist/bandtune-<version>.canopus` |
| `python plugin/pack.py` | builds the plugin: `dist/BandTune-plugin-<version>.abp` |
| `cargo test` | tests everything that needs no band |

The plugin comes out the same byte for byte everywhere. The module's bytes depend on the folder it is
built in. The released file was built in `/work/BandTune`, with Canopus in `/work/Canopus`.

To try a module that you built, open your band in AstroBox, go to its Canopus modules and add the
`.canopus` file there.

## What is where

| | |
|---|---|
| [crates/band-player-core](crates/band-player-core) | songs, playlists, play order, and how the pages look |
| [crates/band-upload](crates/band-upload) | the messages between plugin and band, and the band's side of them |
| [crates/bluetooth-audio-core](crates/bluetooth-audio-core) | the Bluetooth protocols and the MP3 stream |
| [crates/band-firmware](crates/band-firmware) | the functions of each firmware that it calls |
| [crates/bluetooth-audio-device](crates/bluetooth-audio-device) | the module itself: puts the others to work on the band |
| [plugin](plugin) | the AstroBox plugin |
| [tests/firmware](tests/firmware) | runs the finished module against the firmware's own code on a PC |
| [tools/icons.py](tools/icons.py) | draws all icons |

`cargo run -p band-player-core --example preview -- FOLDER` draws every page as a picture.

## Credits and licenses

BandTune is free software under the [AGPL-3.0](LICENSE).

It is based on [Canopus-Module-BluetoothAudio](https://github.com/Searchstars/Canopus-Module-BluetoothAudio)
by Searchstars, Alittlejelly and lesetong (AGPL-3.0), in the state of 1 November 2026. That module
connects the band to headphones for other apps. What has changed since December 2026 is in
[CHANGELOG.md](CHANGELOG.md).

| Part | License |
|---|---|
| [third_party/sbc](third_party/sbc): the SBC encoder of BlueZ | LGPL-2.1-or-later |
| [third_party/nanomp3](third_party/nanomp3): the MP3 decoder, a translation of minimp3 | MIT or Apache-2.0 |
| AstroBox's plugin interface in [plugin/astrobox/wit](plugin/astrobox/wit) | [MIT](plugin/astrobox/LICENSE-AstroBox-Plugin-WIT) |
| Packages from crates.io in the plugin: jpeg-decoder, png, wit-bindgen and what they use | MIT, Apache-2.0 or Zlib |

Much of the code was written with the help of AI (Claude). It was tested on a real Band 10 NFC, in an
emulator and with the tests in this repository.
