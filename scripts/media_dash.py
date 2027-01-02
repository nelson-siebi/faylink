"""Conservative clear static DASH SegmentList (single fragmented MP4 track)."""
import argparse
import os
import re
import subprocess
import tempfile
import time
import xml.etree.ElementTree as ET
from pathlib import Path
from urllib.parse import urljoin, urlsplit
from urllib.request import ProxyHandler, Request, build_opener

from media_resume import media_workspace
from local_catalog import validate_new_destination
from media_hls import (MAX_PLAYLIST, MAX_SEGMENTS, MAX_OUTPUT, NoRedirect,
                       origin, check_cancel, batch_fetch)

NS = "{urn:mpeg:dash:schema:mpd:2011}"


def only_children(element, names):
    if any(child.tag not in {NS + name for name in names} for child in element):
        raise ValueError("unsupported DASH element")


def one(element, name):
    items = element.findall(NS + name)
    if len(items) != 1:
        raise ValueError("one " + name + " required")
    return items[0]


def parse_mpd(data, base, max_segments=MAX_SEGMENTS):
    if not 1 <= max_segments <= MAX_SEGMENTS or len(data) > MAX_PLAYLIST:
        raise ValueError("manifest limit")
    # UTF-8 only, no DTD/entity or processing instructions beyond XML header.
    xml = data.decode("utf-8-sig")
    xml = re.sub(r"^<\?xml [^?]{1,200}\?>", "", xml, count=1)
    if "<!" in xml or "<?" in xml or "\x00" in xml:
        raise ValueError("unsupported XML declaration")
    root = ET.fromstring(xml)
    if root.tag != NS + "MPD" or root.get("type") != "static":
        raise ValueError("only static DASH")
    only_children(root, ["Period"])
    period = one(root, "Period")
    only_children(period, ["AdaptationSet"])
    adaptation = one(period, "AdaptationSet")
    only_children(adaptation, ["Representation"])
    rep = one(adaptation, "Representation")
    only_children(rep, ["SegmentList"])
    if rep.get("mimeType", adaptation.get("mimeType")) not in ("audio/mp4", "video/mp4"):
        raise ValueError("only one fMP4 track")
    listing = one(rep, "SegmentList")
    only_children(listing, ["Initialization", "SegmentURL"])
    init = one(listing, "Initialization")
    if set(init.attrib) != {"sourceURL"} or len(init):
        raise ValueError("only complete initialization resource")
    segments = listing.findall(NS + "SegmentURL")
    if not segments or len(segments) > max_segments or len(segments) + 1 > MAX_SEGMENTS:
        raise ValueError("invalid segment count")
    if any(set(v.attrib) != {"media"} or len(v) for v in segments):
        raise ValueError("no external index or range")
    # Prevent unimplemented attributes and URL indirection from silently changing interpretation.
    for node, allowed in (
        (root, {"type", "mediaPresentationDuration", "minBufferTime", "profiles"}),
        (period, {"id", "start", "duration"}),
        (adaptation, {"id", "mimeType", "contentType", "segmentAlignment"}),
        (rep, {"id", "bandwidth", "mimeType", "codecs", "width", "height", "audioSamplingRate", "frameRate"}),
        (listing, {"timescale", "duration", "startNumber"}),
    ):
        if set(node.attrib) - allowed:
            raise ValueError("unsupported DASH attribute")
    host = origin(base)
    urls = [urljoin(base, u) for u in [init.attrib["sourceURL"], *[v.attrib["media"] for v in segments]]]
    if any(origin(url) != host or not urlsplit(url).path.lower().endswith((".mp4", ".m4s")) for url in urls):
        raise ValueError("unsupported segment URL")
    return urls


def load_mpd(url, cancel=None):
    origin(url)
    check_cancel(cancel)
    with build_opener(ProxyHandler({}), NoRedirect()).open(Request(url, headers={"Accept-Encoding":"identity"}), timeout=15) as response:
        if response.status != 200 or response.headers.get("Content-Encoding", "identity").lower() != "identity":
            raise ValueError("unsupported response")
        data = bytearray()
        deadline = time.monotonic() + 30
        while len(data) <= MAX_PLAYLIST:
            check_cancel(cancel)
            if time.monotonic() >= deadline:
                raise TimeoutError("manifest deadline")
            block = response.read1(min(65536, MAX_PLAYLIST + 1 - len(data)))
            if not block:
                break
            data.extend(block)
        return parse_mpd(data, url)


def inspect_boxes(path, required, allowed):
    """Strict top-level structural check, not playback or a DRM detector."""
    size = path.stat().st_size
    seen = set()
    with path.open("rb") as stream:
        while stream.tell() < size:
            start = stream.tell()
            header = stream.read(8)
            if len(header) != 8:
                raise ValueError("truncated box")
            length = int.from_bytes(header[:4], "big")
            kind = header[4:]
            if length < 8 or start + length > size or kind not in allowed:
                raise ValueError("unsupported MP4 box")
            stream.seek(start + length)
            seen.add(kind)
    if not required <= seen:
        raise ValueError("missing MP4 boxes")
    return size


def assemble_mp4(parts, target, *, max_output=MAX_OUTPUT, cancel=None, progress=None):
    total = 0
    with target.open("xb") as output:
        for i, part in enumerate(parts):
            check_cancel(cancel)
            required = {b"ftyp", b"moov"} if i == 0 else {b"moof", b"mdat"}
            allowed = required | {b"free", b"styp", b"sidx"}
            size = inspect_boxes(part, required, allowed)
            if total + size > max_output:
                raise ValueError("output limit")
            with part.open("rb") as stream:
                while True:
                    check_cancel(cancel)
                    data = stream.read(65536)
                    if not data:
                        break
                    total += len(data)
                    if total > max_output:
                        raise ValueError("output limit")
                    output.write(data)
                    if progress:
                        progress("assemble", total, None)
        output.flush()
        os.fsync(output.fileno())
    return total


def download_dash(engine, url, output, *, max_tasks=2, timeout=1800, cancel=None, progress=None, digest_file=None):
    engine, output = Path(engine).resolve(strict=True), validate_new_destination(output)
    if output.suffix.lower() != ".mp4":
        raise ValueError("choose a new .mp4 destination")
    if not 1 <= max_tasks <= 16 or not 1 <= timeout <= 86400:
        raise ValueError("invalid transfer limits")
    if progress:
        progress("manifest", 0, None)
    urls = load_mpd(url, cancel)
    with media_workspace(output, url, urls, digest_file) as (root, digests):
        parts = batch_fetch(engine, urls, root, max_tasks=max_tasks, timeout=timeout, cancel=cancel, progress=progress, digests=digests)
        with tempfile.TemporaryDirectory(prefix=".faylink-assembly-", dir=output.parent) as directory:
            target = Path(directory) / "assembled.mp4"
            if progress:
                progress("assemble", 0, None)
            count = assemble_mp4(parts, target, cancel=cancel, progress=progress)
            check_cancel(cancel)
            os.link(target, output)
            return count


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest")
    parser.add_argument("output", type=Path)
    parser.add_argument("--engine", type=Path, required=True)
    parser.add_argument("--resume-digests", type=Path, help="trusted ordered resource SHA-256 list, initialization first")
    args = parser.parse_args()
    try:
        print("Bytes assembled:", download_dash(args.engine, args.manifest, args.output, digest_file=args.resume_digests))
    except (OSError, ValueError, ET.ParseError, subprocess.SubprocessError):
        parser.exit(1, "DASH transfer refused or failed; verify authorized clear static single-track format.\n")


if __name__ == "__main__":
    main()
