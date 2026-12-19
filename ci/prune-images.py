"""Deletes the merge request images of the CI image that are no longer needed (docs/release.md,
CI image): every `mr-<iid>-<pipeline>` tag of a merge request that is no longer open (merged or
closed), and of an open one every tag but its newest pipeline's. It never touches another tag;
`latest` is protected in the registry besides.

Runs with the job token (`CI_JOB_TOKEN`), which may list the project's merge requests and
registry tags and delete an unprotected tag.
Usage: python3 -I ci/prune-images.py
"""

import json
import os
import re
import urllib.request

API = os.environ["CI_API_V4_URL"]
PROJECT = os.environ["CI_PROJECT_ID"]
REPOSITORY = os.environ["CI_PROJECT_PATH"] + "/ci"
TAG = re.compile(r"^mr-(\d+)-(\d+)$")


def call(method, path):
    request = urllib.request.Request(f"{API}/projects/{PROJECT}/{path}", method=method)
    request.add_header("JOB-TOKEN", os.environ["CI_JOB_TOKEN"])
    with urllib.request.urlopen(request, timeout=60) as response:
        body = response.read()
        return json.loads(body) if body else None, response.headers.get("X-Next-Page", "")


def every(path):
    items, page = [], "1"
    while page:
        separator = "&" if "?" in path else "?"
        batch, page = call("GET", f"{path}{separator}per_page=100&page={page}")
        items.extend(batch)
    return items


def main():
    repositories = [r for r in every("registry/repositories") if r["path"] == REPOSITORY]
    if not repositories:
        print(f"prune-images: no repository {REPOSITORY}")
        return
    repository = repositories[0]["id"]
    open_requests = {r["iid"] for r in every("merge_requests?state=opened")}
    newest = {}
    tags = []
    for tag in every(f"registry/repositories/{repository}/tags"):
        match = TAG.match(tag["name"])
        if match:
            iid, pipeline = int(match.group(1)), int(match.group(2))
            tags.append((tag["name"], iid, pipeline))
            if iid in open_requests:
                newest[iid] = max(newest.get(iid, 0), pipeline)
    for name, iid, pipeline in tags:
        if iid in open_requests and pipeline == newest[iid]:
            continue
        reason = "an older image of the open !%d" % iid if iid in open_requests else "!%d is not open" % iid
        call("DELETE", f"registry/repositories/{repository}/tags/{name}")
        print(f"prune-images: deleted {name} ({reason})")
    print(f"prune-images: {len(tags)} merge request images, open merge requests {sorted(open_requests)}")


main()
