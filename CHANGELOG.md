# Changes

## 1.0.1

- The button at the bottom of the player names the playlist that plays and leads to it. While all
  songs play, it leads to the library as before.
- A blue rim shows what plays: the playlist in the library, and the song in every list.

播放页底部的按钮会显示正在播放的歌单，点按即可打开；播放全部歌曲时仍回到曲库。正在播放的歌单和歌曲带有蓝色边框。

## 1.0.0

The first public version. 首个公开版本。

### Compared with Canopus-Module-BluetoothAudio

BandTune began as [that module](https://github.com/Searchstars/Canopus-Module-BluetoothAudio), in
the state of 1 November 2026 (commit `a7ab251`). It made the band connect to headphones and played
what other apps wrote to a device file. BandTune is a music player of its own. Since December 2026:

- **New:** the library, playlists and play order, the pages and their icons, the sleep timer, songs
  from AstroBox and the plugin for it, and the functions of firmware 3.1.33 of the Band 10.
- **Sound:** the quality can be chosen up to bitpool 53, with separate or joint stereo. A change
  takes effect while the music plays, without a break or a click. Before, it stayed at 39 at most.
- **Songs follow each other properly:** every song is paused and started as the headphones expect it,
  and the packet numbers go on. Before, AirPods played no second song without new pairing.
- **Interruptions:** the next seconds of a song always lie in memory, missed time is not sent all at
  once, and headphones that have fallen silent are started again by themselves.
- **Screen and phone:** music goes before drawing and before the connection to the phone.
- **Headphones** that the band is paired with are found again, even if the module's own files are lost.
- **Removed:** other bands, the page for connecting headphones to other apps with its device file, the
  installer watch faces, and the test sound. The original module still has all of that.
