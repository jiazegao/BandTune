<img src="docs/icon.png" width="96" alt="">

# 随环听 BandTune

[English](README.md)

随环听是小米手环 10 NFC 上的音乐播放器。歌曲存放在手环里，通过蓝牙直接播放到耳机，不需要手机在旁边。

![曲库、歌曲列表、播放器、单曲、进度和音频页面](docs/pages-zh.png)

它是 [Canopus](https://github.com/AstralSightStudios/Canopus) 的一个模块。Canopus 可以为小米手环添加原生应用。
歌曲通过 [AstroBox](https://astrobox.online) 插件传到手环，插件也在本仓库中。

随环听与小米、Apple 均无关联，请自行承担使用风险。

## 功能

- 播放 MP3，音质可达蓝牙标准编码 SBC 常用的最高档（bitpool 53）；无线信号跟不上时会自动降低音质
- 曲库显示全部歌曲、封面和歌手，另有四个歌单：我喜欢、歌单 1 至 3。每个列表都有自己的播放顺序：顺序播放、列表循环、单曲循环、随机播放
- 前进、后退 10 秒，定时关闭
- 支持耳机按键，也可以在手环上调节耳机音量
- 按下播放键就会自动连接用过的耳机
- 重启或更新后，仍然记得上次的歌曲、进度和所有设置
- 正在播放时，也可以用 AstroBox 传歌和删歌
- 也可以在 AstroBox 中管理歌单、调整音频设置和选择耳机
- 界面支持中文和英文，跟随手环的系统语言

## 使用条件

| | |
|---|---|
| 手环 | 小米手环 10 NFC，固件版本 **3.1.33**。其他固件上不会启动。不带 NFC 的手环 10 使用完全相同的固件，理论上也可以使用，但还没有人试过。 |
| Canopus | 2.1.1 或更高版本，即 AstroBox 中的 Canopus 表盘（手环上显示为 v0.2.1） |
| AstroBox | 2.2.6 或更高版本 |
| 耳机 | 已用 AirPods Pro 2 测试。其他耳机只要支持 44.1 kHz 双声道 SBC，应该也可以使用，绝大多数耳机都支持。 |
| 歌曲 | 44.1 kHz 双声道 MP3，大部分音乐文件都是这种格式 |

### 其他手环

安装包中也包含下列手环的版本。它们都已在运行手环原版固件的模拟器中测试过：所有页面、配对、播放、用 AstroBox 传歌、重启和超长续航模式。**目前还没有人在真机上试过。**无线信号、屏幕和续航的实际表现，只有真机才能说明。

| 手环 | 固件版本 |
|---|---|
| 小米手环 11、手环 11 NFC | **4.100.179** 或 **4.100.211** |
| 小米手环 10 Pro | **3.101.043** |
| 小米手环 9 Pro | **3.1.190** |

以上都是 Canopus 支持的国行固件。在其他固件上，随环听不会启动。

## 安装

1. 在 AstroBox 中安装 Canopus。在手环上切换到 **Canopus** 表盘，点按**安装 Canopus**。
2. 在 AstroBox 中安装随环听和随环听插件。
3. 在手环上打开应用列表，依次进入**更多**、**Canopus 管理器**、**模块**、**bandtune**，点按**启用**，再点按**立即激活**。
4. 随环听会出现在应用列表的**更多**里。第一次使用时，先点按一首歌，再点按**未连接**，让耳机进入配对模式，然后点按**搜索耳机**。

**手环每次重启后**，需要切换到 Canopus 表盘，点按一次**安装 Canopus**，随环听就会自动恢复。

## 传歌

在 AstroBox 中打开随环听插件，点按**添加歌曲**。歌曲会依次发送，并出现在曲库里。在插件里勾选歌曲，可以批量删除。

手环熄屏并且没有播放音乐时，传输最快。其他时候会主动降低速度，避免音乐或画面卡顿。

## 在 AstroBox 中设置

插件还有三个页面。每次点按都会立即生效，手环上也会同步显示。

- **歌单：** 勾选歌单里的歌曲，调整顺序，设置播放顺序。正在播放的歌单会立即更新。
- **音频：** 音量、音质、联合立体声、耳机预存和定时关闭。
- **耳机：** 查看手环已配对的耳机，连接、断开、删除配对，或搜索新的耳机。

最后一次点按后，页面会继续与手环同步一分钟，之后不再询问，以节省手环电量。

## 使用提示

- **同一时间只能有一个模块通过蓝牙播放音乐。** 如果已有其他模块在使用，随环听不会做任何改动，并提示重启手环。
- **使用 AirPods 时，“耳机预存”请保持 0 秒**（默认值）。设得更高时，AirPods Pro 2 会没有声音；改回 0 秒，暂停后再播放即可恢复。
- **联合立体声**在较低音质下可能更好听，在 53 时差别不大。
- **耗电：** 在真机上测试过两次，播放一小时音乐约消耗 4% 到 6% 的电量。
- **“信息”页面里的数字**显示音乐传到耳机的情况，例如断音次数、延迟及其原因。声音不正常时可以参考。

## 对手环的改动

手环重启后，只有应用列表里的图标。第一次打开随环听，或打开插件的“歌单”、“音频”、“耳机”页面之后，会有以下改动，全部只存在于内存中，重启手环即可全部还原。

- **配对：** 固件会拒绝手机以外的所有设备。随环听只接受您选择的耳机，其他请求照常交给固件处理。
- **收到的蓝牙数据**会先经过随环听。它只去掉部分耳机会发送、而固件不认识的一个选项，其余内容保持不变。
- **新增两项蓝牙服务：** 手环会显示为可控制的音乐播放设备。
- **触摸芯片：** 触摸芯片没有响应时，原固件会等待约一秒，期间整个系统停住。随环听把等待缩短到 20 毫秒，之后由固件重新询问。
- **任务优先级：** 连接耳机期间，蓝牙任务优先于画面绘制和与手机的通信。

存储中有两个文件夹：`/data/band_player` 存放歌曲、歌单和设置，`/data/canopus/m.bandtune` 存放图标。固件本身不会被修改。

## 更新与卸载

更新时直接安装新版本，再重启手环。歌曲、歌单和设置都会保留。

要彻底卸载：

1. 在随环听曲库的末尾打开**信息**，点按两次**删除全部数据**。歌曲、歌单、设置和图标都会删除，耳机配对也会解除。随表盘安装的歌曲（“歌曲包”）需要删除对应的表盘。
2. 在 Canopus 管理器中打开**模块**、**bandtune**，点按**移除**。
3. 重启手环。

## 从源代码构建

开发和测试使用的版本：

| | |
|---|---|
| Rust | 1.101.0，由 [rust-toolchain.toml](rust-toolchain.toml) 指定 |
| clang、ld.lld | 18 |
| Canopus | 提交 `cc4eb43b`，命令行工具版本 0.2.1 |

Canopus 需要与本项目放在同一个上级文件夹里：

```sh
git clone https://github.com/AstralSightStudios/Canopus
git -C Canopus checkout cc4eb43b
cargo install --path Canopus/cli/canopus
git clone https://github.com/jiazegao/BandTune
cd BandTune
```

| | |
|---|---|
| `canopus package --build` | 构建模块：`dist/bandtune-<版本>.canopus` |
| `python plugin/pack.py` | 构建插件：`dist/BandTune-plugin-<版本>.abp` |
| `cargo test` | 运行所有不需要手环的测试 |

插件在任何电脑上构建，结果都逐字节相同。模块的结果与构建所在的文件夹有关：发布的文件在 `/work/BandTune` 中构建，Canopus 位于 `/work/Canopus`。

想试用自己构建的模块，可以在 AstroBox 的设备页面进入“Canopus 模块”，添加 `.canopus` 文件。

各部分源代码的说明见 [README.md](README.md#what-is-where)。

## 致谢与许可

随环听是自由软件，采用 [AGPL-3.0](LICENSE) 许可。

它基于 Searchstars、Alittlejelly 和 lesetong 的
[Canopus-Module-BluetoothAudio](https://github.com/Searchstars/Canopus-Module-BluetoothAudio)（AGPL-3.0，2026 年 11 月 1 日的版本）。
原模块的作用是让手环连接耳机，供其他应用播放声音。2026 年 12 月以来的改动见 [CHANGELOG.md](CHANGELOG.md)。

| 部分 | 许可 |
|---|---|
| [third_party/sbc](third_party/sbc)：BlueZ 的 SBC 编码器 | LGPL-2.1-or-later |
| [third_party/nanomp3](third_party/nanomp3)：MP3 解码器，由 minimp3 移植 | MIT 或 Apache-2.0 |
| [plugin/astrobox/wit](plugin/astrobox/wit) 中的 AstroBox 插件接口 | [MIT](plugin/astrobox/LICENSE-AstroBox-Plugin-WIT) |
| 插件使用的 crates.io 软件包：jpeg-decoder、png、wit-bindgen 及其依赖 | MIT、Apache-2.0 或 Zlib |

许多代码借助 AI（Claude）编写，并在手环 10 NFC 真机、模拟器和本仓库的测试中验证过。
