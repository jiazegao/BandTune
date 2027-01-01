# Tests against the firmware

These scripts run the finished module on a PC. The processor is Unicorn's, and where the module calls
the firmware's Bluetooth code, the real firmware answers. Files, timers, the other end of the radio and
the headphones are imitated, so a test can let the power fail before any change on the storage, lose
messages or make the headphones behave badly.

They show nothing about the radio itself or about the speed of a real band.

| | |
|---|---|
| `band10_firmware_calls.py` | each firmware function that the module calls |
| `band10_player_bench.py` | using the player: pages, playlists, quality, pauses, updates, damaged files |
| `band10_player_hard.py` | bad days: busy storage, lost answers, headphones that come and go, random sessions |
| `band10_player_air.py` | what is heard when the radio is slow or pauses |
| `band10_player_lists.py` | playlists and deleting, with power cuts at every step and random sessions |
| `band10_player_phone.py` | songs that the phone sends and deletes |
| `band10_module_bench.py` | the bench that the others stand on |

## What they need

- Python 3.12 with `unicorn`, `ffmpeg`, `clang` and `ld.lld`
- `CANOPUS_O66_3133` in the environment: where the file `vela_ap.bin` of firmware 3.1.33 lies. It
  belongs to Xiaomi and is not here. Its SHA-256 is at the top of `band10_firmware_calls.py`.
- the module: `canopus package --build` in the main folder

```sh
python tests/firmware/band10_firmware_calls.py
python tests/firmware/band10_player_bench.py
```

Each script runs its scenarios side by side and prints one line for each.
