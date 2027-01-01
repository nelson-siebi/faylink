# Media candidate (ADR-040)
Only download media that the user is authorized to access and save. No extraction from streaming platforms, DRM bypass, keys, cookies, or protected content acquisition.
The optional Python CLI accepts a direct finite, clear, same-origin HLS media playlist containing MPEG-TS segments. It downloads through the existing Rust batch engine and assembles in playlist order into a new .ts file without replacement. It rejects master/live/encrypted playlists, query-bearing URLs, cross-origin segments, initialization maps, byte ranges, discontinuities and unsupported tags. Playlist fetch redirects are refused; transport behavior for segments follows the HTTP engine policy.
```sh
python scripts/media_hls.py URL output.ts --engine /path/to/faylink --max-tasks 4
```
Python 3.11+ is needed for this optional CLI; it is not a standalone GUI feature. The source launcher archive includes it.
Bounds: 1 MiB playlist, 1024 segments, 16 GiB assembled output, configurable engine timeout. Assembly size limit is not a hard network/disk quota; temporary segments may consume more space before verification. No durable media resume. Packet sync checking is structural, not playback verification. Synthetic fixtures only; real authorized playback and OS acceptance remain release gates.
