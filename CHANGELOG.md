# Changes

## 1.2.0 (not released)

- **More bands:** the Band 11 and 11 NFC, the Band 10 Pro and the Band 9 Pro, each with the firmwares
  that the [readme](README.md#other-bands) names. They ran in an emulator, not yet on a real band.
- Names of headphones can be longer now.

新增手环 11、手环 11 NFC、手环 10 Pro 和手环 9 Pro 的版本，已在模拟器中测试，尚未在真机上验证。

## 1.1.2

- A playlist that plays follows its changes at once, whether they are made on the band or in AstroBox:
  songs that were added, taken out or moved. The song that plays goes on without a break. If it is
  taken out itself, the next song of the playlist begins. Before, the playlist went on as it was until
  a song was picked from it again.

歌单正在播放时，在手环或 AstroBox 中添加、移除歌曲或调整顺序会立即生效，当前歌曲不会中断；如果移除的正是当前歌曲，则自动播放歌单中的下一首。此前需要重新从歌单中选择歌曲才会更新。

## 1.1.1

- After the band's battery saver, BandTune said "Bluetooth is off" until the band was restarted. Now
  it finds Bluetooth again by itself.

退出手环的超长续航模式后，随环听不再一直显示“蓝牙已关闭”，无需重启手环即可重新连接耳机。

## 1.1.0

The AstroBox plugin can do everything now that the pages on the band can set up. It has three new
pages for that:

- **Playlists:** choose the songs of a list with ticks, sort them, and set the play order of every
  list. Sorting is only possible here.
- **Audio:** volume, quality, joint stereo, kept ready, and the sleep timer.
- **Headphones:** see those that the band is paired with, connect, disconnect, change over from one
  to the other, search for new ones, and unpair.

What the band shows and what the plugin shows is always the same, and all of it works while music
plays or a song is being sent. Songs can still be sent if only one of the two is new: the plugin
then says which one to update.

AstroBox 插件新增“歌单”、“音频”和“耳机”三个页面，手环上的设置现在都可以在 AstroBox 中完成：选择歌曲并调整顺序，设置播放顺序、音量、音质、联合立体声、耳机预存和定时关闭，查看已配对的耳机，连接、切换、搜索或删除配对。播放音乐或传歌时也可以使用。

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
