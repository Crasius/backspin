"""Fetches the release programs that the merge request of a tagged commit built, so the tag's
pipeline builds and checks nothing again (docs/release.md, The publish).

They count only when GitLab and git prove that the merge request checked and built exactly the
tagged files:
- the commit is the merge commit of a merge request and has the tree of that request's head;
- every job of the head's last merge request pipeline is green, the checks and the parts.
Its configuration and scripts are then the tagged ones too, and each file comes from the job that
wrote it, by the job's id. No other job can write there.

Exit 0 with the parts in dist-parts/, 3 when something is not proven or a part is gone (the reason
is printed). An unexpected answer of GitLab is an error (exit 1), never "not proven".

Runs with the job token (`CI_JOB_TOKEN`). Needs the commit and its parents (GIT_DEPTH 2 or more).
Usage: python3 -I ci/release-proof.py [--checks]
  --checks   ask only for the green checks: an add-on alone is built in its own tag's pipeline
"""

import io
import json
import os
import subprocess
import sys
import urllib.error
import urllib.request
import zipfile
from concurrent.futures import ThreadPoolExecutor

API = f"{os.environ['CI_API_V4_URL']}/projects/{os.environ['CI_PROJECT_ID']}"
PARTS = "dist-parts/"


class NotProven(Exception):
    pass


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_):
        return None


def get(path, missing_ok=False):
    """The body of a GitLab answer, or None for a 404 when that is an answer. GitLab may send a file
    from its object storage: the second request goes there without the token."""
    request = urllib.request.Request(f"{API}/{path}", headers={"JOB-TOKEN": os.environ["CI_JOB_TOKEN"]})
    try:
        with urllib.request.build_opener(NoRedirect).open(request, timeout=60) as response:
            return response.read()
    except urllib.error.HTTPError as error:
        if error.code == 404 and missing_ok:
            return None
        if error.code not in (301, 302, 303, 307, 308):
            raise
        location = error.headers["Location"]
    with urllib.request.urlopen(location, timeout=120) as response:
        return response.read()


def git(*arguments):
    return subprocess.run(["git", *arguments], check=True, stdout=subprocess.PIPE, text=True).stdout.strip()


def merged_request():
    """The iid and the head of the merge request that became this commit."""
    commit = git("rev-parse", "HEAD")
    parents = git("rev-list", "--parents", "--max-count=1", "HEAD").split()[1:]
    if len(parents) != 2:
        raise NotProven(f"{commit} is no merge commit")
    head = parents[1]
    if git("rev-parse", "HEAD^{tree}") != git("rev-parse", f"{head}^{{tree}}"):
        raise NotProven(f"{commit} has other files than {head}, which the merge request checked")
    for request in json.loads(get(f"repository/commits/{head}/merge_requests?state=merged&per_page=100")):
        if request["sha"] == head and request["merge_commit_sha"] == commit:
            return request["iid"], head
    raise NotProven(f"no merge request with the head {head} became {commit}")


def green_jobs(iid, head):
    pipelines = json.loads(get(f"pipelines?source=merge_request_event&sha={head}&order_by=id&sort=desc&per_page=20"))
    pipelines = [p for p in pipelines if p["ref"] == f"refs/merge-requests/{iid}/head"]
    if not pipelines:
        raise NotProven(f"!{iid} has no pipeline at {head}")
    pipeline = pipelines[0]["id"]
    jobs = json.loads(get(f"pipelines/{pipeline}/jobs?per_page=100"))
    if len(jobs) >= 100:
        raise RuntimeError(f"pipeline {pipeline} has more jobs than one page shows")
    red = [f"{job['name']}: {job['status']}" for job in jobs if job["status"] != "success"]
    if red:
        raise NotProven(f"pipeline {pipeline} of !{iid} is not green: {', '.join(red)}")
    print(f"release-proof: pipeline {pipeline} of !{iid} checked exactly these files")
    return jobs


def fetch(job):
    archive = get(f"jobs/{job['id']}/artifacts", missing_ok=True)
    if archive is None:
        raise NotProven(f"the files of {job['name']} are gone")
    with zipfile.ZipFile(io.BytesIO(archive)) as files:
        for entry in files.infolist():
            if not entry.filename.startswith(PARTS) or ".." in entry.filename.split("/"):
                raise RuntimeError(f"{job['name']} holds {entry.filename}, which is no release part")
            path = files.extract(entry)
            # zipfile leaves the modes out.
            if not entry.is_dir() and entry.external_attr >> 16:
                os.chmod(path, (entry.external_attr >> 16) & 0o777)
    print(f"release-proof: {job['name']}, {len(archive)} bytes from job {job['id']}")


def main():
    try:
        iid, head = merged_request()
        jobs = green_jobs(iid, head)
        if sys.argv[1:] == ["--checks"]:
            return
        parts = [job for job in jobs if job["name"].startswith("release-part")]
        if not parts:
            raise NotProven(f"!{iid} built no release programs")
        with ThreadPoolExecutor(len(parts)) as pool:
            list(pool.map(fetch, parts))
    except NotProven as reason:
        print(f"release-proof: {reason}")
        sys.exit(3)


main()
