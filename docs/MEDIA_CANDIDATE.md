# Media candidate (ADR-040)
Only download media that the user is authorized to access and save. No extraction from streaming platforms, DRM bypass, keys, cookies, or protected content acquisition.
The optional Python CLI accepts a direct finite, clear, same-origin HLS media playlist containing MPEG-TS segments. It downloads through the existing Rust batch engine and assembles in playlist order into a new .ts file without replacement. It rejects master/live/encrypted playlists, query-bearing URLs, cross-origin segments, initialization maps, byte ranges, discontinuities and unsupported tags. Playlist fetch redirects are refused; transport behavior for segments follows the HTTP engine policy.
```sh
python scripts/media_hls.py URL output.ts --engine /path/to/faylink --max-tasks 4
```
Python 3.11+ is needed for this optional CLI; it is not a standalone GUI feature. The source launcher archive includes it.
Bounds: 1 MiB playlist, 1024 segments, 16 GiB assembled output, configurable engine timeout. Assembly size limit is not a hard network/disk quota; temporary segments may consume more space before verification. No durable media resume. Packet sync checking is structural, not playback verification. Synthetic fixtures only; real authorized playback and OS acceptance remain release gates.

## DASH candidate (ADR-043)
Optional single-track static DASH MPD with explicit Representation-level SegmentList and complete initialization / media files (same-origin .mp4/.m4s). Reject unknown elements/attributes, DTD/entities, query links, ContentProtection, live, templates, ranges, multiple tracks, external indices and BaseURL. No license/key acquisition or decryption. Structural top-level ISO BMFF checks only, not a detector of hidden encryption or a guarantee of playable output. The user must supply clear authorized media. No audio/video muxing or remuxing. Synthetic fixture verifies exact assembly, not playback.
```sh
python scripts/media_dash.py URL result.mp4 --engine /path/to/faylink
```
The separate optional desktop lane accepts .mpd links and .mp4 destinations. Same staging/output bounds and no hard aggregate network-size guarantee as HLS.
