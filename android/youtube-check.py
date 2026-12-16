#!/usr/bin/env python3
"""youtube-check.py LIST [NEW]: are the ways the app asks YouTube for songs (youtube.json) still
good? Each one, and each of yt-dlp's that needs no JavaScript, gets a few songs whole, a
megabyte at a time as the app does. A better list is written to NEW.

It ends with 0: the list is fine as it is. 10: NEW has a better one. 1: none of them works."""
import ast
import json
import sys
import time
import urllib.error
import urllib.request

YTDLP = "https://raw.githubusercontent.com/yt-dlp/yt-dlp/master/yt_dlp/extractor/youtube/_base.py"
SAFARI = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15"
SONGS = ["9bZkp7q19f0", "YQHsXMglC9A", "kJQP7kiw5Fk", "hTWKbfoikeg"]
PIECE = 1 << 20
# between songs: YouTube takes many at once for a bot
REST = 8


def get(url, agent=SAFARI, headers=None, data=None):
    r = urllib.request.Request(url, data=data, headers={"User-Agent": agent, **(headers or {})})
    with urllib.request.urlopen(r, timeout=30) as a:
        return a.read()


def visitor():
    t = get("https://www.youtube.com/sw.js_data").decode()
    return json.loads(t[t.index("["):])[0][2][0][0][13]


def whole(way, song):
    """"" when the song comes whole, else what went wrong"""
    try:
        vd, c = visitor(), way["client"]
        body = {"context": {"client": {**c, "hl": "en", "gl": "US", "visitorData": vd}}, "videoId": song, "contentCheckOk": True, "racyCheckOk": True}
        v = json.loads(get("https://www.youtube.com/youtubei/v1/player?prettyPrint=false", way["user_agent"], {
            "Content-Type": "application/json", "X-YouTube-Client-Name": str(way["number"]), "X-YouTube-Client-Version": c["clientVersion"],
            "X-Goog-Visitor-Id": vd, "Origin": "https://www.youtube.com"}, json.dumps(body).encode()))
        files = [f for f in v.get("streamingData", {}).get("adaptiveFormats", []) if f["mimeType"].startswith("audio/mp4") and "url" in f and "contentLength" in f]
        if not files:
            return v.get("playabilityStatus", {}).get("status", "nothing") + ", no audio"
        f = max(files, key=lambda f: f["bitrate"])
        size = int(f["contentLength"])
        for at in range(0, size, PIECE):
            to = min(at + PIECE, size) - 1
            try:
                if len(get(f["url"], "ureq", {"Range": f"bytes={at}-{to}"})) != to - at + 1:
                    return f"stopped at {at}"
            except urllib.error.HTTPError as e:
                return f"HTTP {e.code} at {at}"
        return ""
    except Exception as e:
        return f"{type(e).__name__}: {e}"


def ytdlp():
    """yt-dlp's clients that need no JavaScript (its file is read, never run)"""
    out = []
    for node in ast.parse(get(YTDLP).decode()).body:
        if not (isinstance(node, ast.Assign) and getattr(node.targets[0], "id", "") == "INNERTUBE_CLIENTS"):
            continue
        for entry in node.value.values:
            e = {k.value: v for k, v in zip(entry.keys, entry.values) if isinstance(k, ast.Constant)}
            try:
                if ast.literal_eval(e["REQUIRE_JS_PLAYER"]) is not False:
                    continue
                c = dict(ast.literal_eval(e["INNERTUBE_CONTEXT"])["client"])
                out.append({"number": int(ast.literal_eval(e["INNERTUBE_CONTEXT_CLIENT_NAME"])), "user_agent": c.pop("userAgent"), "client": c})
            except (KeyError, ValueError):
                continue
    return out


def main():
    old = json.load(open(sys.argv[1]))
    try:
        theirs = ytdlp()
    except Exception as e:
        print(f"yt-dlp's clients couldn't be read: {e}")
        theirs = []
    ways = old["clients"] + [w for w in theirs if w not in old["clients"]]
    good = []
    for w in ways:
        wrong = []
        for s in SONGS:
            wrong.append(whole(w, s))
            time.sleep(REST)
        n = wrong.count("")
        print(f"{w['client']['clientName']} {w['client']['clientVersion']}: {n}/{len(SONGS)} whole", *sorted({x for x in wrong if x}), sep="; ", flush=True)
        good.append((n, w))
    best = max(n for n, _ in good)
    if best == 0:
        print("none of them works")
        return 1
    # the first one still gives nearly every song: left alone (one bad answer isn't a change)
    if good[0][0] >= len(SONGS) - 1:
        return 0
    if good[0][0] == best or len(sys.argv) < 3:
        print("the first one fails, and none is better")
        return 0
    # the best first; one of each app, and none that gave nothing
    new, names = [], set()
    for n, w in sorted(good, key=lambda g: -g[0]):
        if n and w["client"]["clientName"] not in names:
            names.add(w["client"]["clientName"])
            new.append(w)
    with open(sys.argv[2], "w") as f:
        json.dump({"version": old["version"] + 1, "clients": new}, f, indent=2)
        f.write("\n")
    print("a better list:", ", ".join(w["client"]["clientName"] for w in new))
    return 10


sys.exit(main())
