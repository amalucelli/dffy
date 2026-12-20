"""Sends requests at a fixed rate and counts how many the limiter turns away."""

import argparse
import time
import urllib.error
import urllib.request


def hit(url: str, key: str | None) -> int:
    request = urllib.request.Request(url)
    if key:
        request.add_header("X-Api-Key", key)
    try:
        with urllib.request.urlopen(request) as res:
            return res.status
    except urllib.error.HTTPError as e:
        return e.code


def run(url: str, key: str | None, rate: float, seconds: float) -> dict[int, int]:
    counts: dict[int, int] = {}
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        status = hit(url, key)
        counts[status] = counts.get(status, 0) + 1
        time.sleep(1 / rate)
    return counts


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("url")
    parser.add_argument("--key", help="the API key to send")
    parser.add_argument("--rate", type=float, default=10)
    parser.add_argument("--seconds", type=float, default=30)
    args = parser.parse_args()
    counts = run(args.url, args.key, args.rate, args.seconds)
    for status, n in sorted(counts.items()):
        print(f"{status}  {n}")


if __name__ == "__main__":
    main()
