#!/usr/bin/env python3
"""Uploads the iOS app's App Store listing from apple/listing/listing.toml through the App
Store Connect API: the en-US copy, the categories, the age rating, the copyright, the content
rights declaration, the App Review notes and contact, and the iPhone and iPad screenshots that
listing-screenshots.py framed. Only `submit` submits anything for review: it checks the version
has all App Review needs, picks the newest valid build, sets it on the version and sends the
version to App Review.

usage: apple/scripts/app-store-listing.py upload <frames>   set it all, then show it
       apple/scripts/app-store-listing.py submit            submit the version for review
       apple/scripts/app-store-listing.py show              read the listing back
       apple/scripts/app-store-listing.py get <path>        print an API resource as JSON

The App Review contact comes from listing.toml's [review] contact_* keys, or from
REVIEW_CONTACT_FIRST_NAME, REVIEW_CONTACT_LAST_NAME, REVIEW_CONTACT_EMAIL and
REVIEW_CONTACT_PHONE in the environment, which win; without them, the contact already saved on
the version in App Store Connect stays. `submit` fails, before it changes anything, without one.

Needs ASC_KEY_ID, ASC_ISSUER_ID and ASC_PRIVATE_KEY (the .p8's contents) in the environment,
as `herder secret run apple-herder/ASC_KEY_ID apple-herder/ASC_ISSUER_ID
apple-herder/ASC_PRIVATE_KEY -- apple/scripts/app-store-listing.py ...` puts them there, and
openssl. The key needs the App Manager role.
"""
import base64
import hashlib
import json
import os
import subprocess
import sys
import tempfile
import time
import tomllib
from datetime import datetime
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
API = "https://api.appstoreconnect.apple.com"
LOCALE = "en-US"
# The screenshot set of each device listing-screenshots.py frames for, by the frames' prefix:
# the 6.9" iPhone's, which takes 1320×2868, and the 13" iPad's, which takes 2064×2752.
DISPLAYS = {"ios": "APP_IPHONE_67", "ipad": "APP_IPAD_PRO_3GEN_129"}
# The version and app info states whose metadata can still change.
EDITABLE = {"PREPARE_FOR_SUBMISSION", "DEVELOPER_REJECTED", "REJECTED", "METADATA_REJECTED"}
# The App Review contact's fields: listing.toml's key, the environment's, and the API's.
CONTACT = [
    ("contact_first_name", "REVIEW_CONTACT_FIRST_NAME", "contactFirstName"),
    ("contact_last_name", "REVIEW_CONTACT_LAST_NAME", "contactLastName"),
    ("contact_email", "REVIEW_CONTACT_EMAIL", "contactEmail"),
    ("contact_phone", "REVIEW_CONTACT_PHONE", "contactPhone"),
]


def b64(data: bytes) -> bytes:
    return base64.urlsafe_b64encode(data).rstrip(b"=")


def token() -> str:
    """A 10-minute ES256 JWT for the API key; the key never leaves a 0600 temp file."""
    # The issuer ID is stored with a trailing newline.
    kid, iss = os.environ["ASC_KEY_ID"].strip(), os.environ["ASC_ISSUER_ID"].strip()
    pem = os.environ["ASC_PRIVATE_KEY"].strip() + "\n"
    now = int(time.time())
    head = b64(json.dumps({"alg": "ES256", "kid": kid, "typ": "JWT"}).encode())
    body = b64(json.dumps({"iss": iss, "iat": now, "exp": now + 600, "aud": "appstoreconnect-v1"}).encode())
    message = head + b"." + body
    with tempfile.TemporaryDirectory() as dir:
        key = os.path.join(dir, "key.p8")
        fd = os.open(key, os.O_WRONLY | os.O_CREAT, 0o600)
        os.write(fd, pem.encode())
        os.close(fd)
        der = subprocess.run(["openssl", "dgst", "-sha256", "-sign", key], input=message,
                             capture_output=True, check=True).stdout
    # openssl signs in DER; a JWT carries r and s as two raw 32-byte integers.
    parts, i = [], 2
    for _ in range(2):
        length = der[i + 1]
        parts.append(der[i + 2:i + 2 + length].lstrip(b"\0").rjust(32, b"\0"))
        i += 2 + length
    return (message + b"." + b64(parts[0] + parts[1])).decode()


class Api:
    def __init__(self) -> None:
        self.jwt, self.minted = token(), time.time()

    def call(self, method: str, path: str, body: dict | None = None) -> dict | None:
        if time.time() - self.minted > 500:
            self.jwt, self.minted = token(), time.time()
        request = urllib.request.Request(
            API + path, method=method, data=json.dumps(body).encode() if body is not None else None,
            headers={"Authorization": "Bearer " + self.jwt, "Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                raw = response.read()
        except urllib.error.HTTPError as error:
            sys.exit(f"{method} {path}: HTTP {error.code}\n{error.read().decode()[:2000]}")
        return json.loads(raw) if raw else None

    def get(self, path: str) -> dict:
        return self.call("GET", path)

    def patch(self, kind: str, id: str, attributes: dict | None = None, relationships: dict | None = None) -> dict:
        data = {"type": kind, "id": id}
        if attributes:
            data["attributes"] = attributes
        if relationships:
            data["relationships"] = relationships
        return self.call("PATCH", f"/v1/{kind}/{id}", {"data": data})["data"]

    def post(self, kind: str, attributes: dict, relationships: dict) -> dict:
        body = {"data": {"type": kind, "relationships": relationships}}
        if attributes:
            body["data"]["attributes"] = attributes
        return self.call("POST", f"/v1/{kind}", body)["data"]


def to(kind: str, id: str) -> dict:
    """A to-one relationship."""
    return {"data": {"type": kind, "id": id}}


def localized(api: Api, path: str) -> dict | None:
    return next((l for l in api.get(path)["data"] if l["attributes"]["locale"] == LOCALE), None)


def editable(items: list[dict], state: str) -> dict:
    found = [item for item in items if item["attributes"].get(state) in EDITABLE]
    if not found:
        sys.exit(f"nothing editable: {[(i['id'], i['attributes'].get(state)) for i in items]}")
    return found[0]


def contact(review: dict, environ: dict, saved: dict | None = None) -> dict | None:
    """The App Review contact as the API names it, when every field of it is set: the one in the
    environment or listing.toml, else the one `saved` on the version's appStoreReviewDetail.

    >>> contact({"contact_first_name": "A", "contact_last_name": "B", "contact_email": "c@d.e"},
    ...         {"REVIEW_CONTACT_PHONE": "+1 555 0100", "REVIEW_CONTACT_EMAIL": "f@g.h"})
    {'contactFirstName': 'A', 'contactLastName': 'B', 'contactEmail': 'f@g.h', 'contactPhone': '+1 555 0100'}
    >>> contact({"contact_first_name": "A"}, {}) is None
    True
    >>> saved = {"contactFirstName": "S", "contactLastName": "T", "contactEmail": "s@t.u",
    ...          "contactPhone": "+1 555 0199", "notes": "old"}
    >>> contact({"contact_first_name": "A"}, {}, saved)
    {'contactFirstName': 'S', 'contactLastName': 'T', 'contactEmail': 's@t.u', 'contactPhone': '+1 555 0199'}
    >>> contact({}, {}, saved | {"contactPhone": None}) is None
    True
    """
    found = {api: (environ.get(env) or review.get(key) or "").strip() for key, env, api in CONTACT}
    if all(found.values()):
        return found
    found = {api: ((saved or {}).get(api) or "").strip() for _, _, api in CONTACT}
    return found if all(found.values()) else None


def problems(person: dict | None, copyright: str | None, rights: str | None, shots: dict) -> list[str]:
    """What App Review needs that the version lacks, given its contact, copyright, the app's
    content rights declaration and how many screenshots each of DISPLAYS' sets holds.

    >>> problems({"contactEmail": "x"}, "2026 herder contributors", "DOES_NOT_USE_THIRD_PARTY_CONTENT",
    ...          {"APP_IPHONE_67": 7, "APP_IPAD_PRO_3GEN_129": 7})
    []
    >>> for problem in problems(None, None, None, {"APP_IPHONE_67": 7}):
    ...     print(problem)
    no App Review contact: set contact_* in listing.toml's [review] or REVIEW_CONTACT_* in the environment, or in App Store Connect
    no copyright: run upload
    no content rights declaration: run upload
    no APP_IPAD_PRO_3GEN_129 screenshots: run upload with its frames
    """
    found = []
    if person is None:
        found.append("no App Review contact: set contact_* in listing.toml's [review] or "
                     "REVIEW_CONTACT_* in the environment, or in App Store Connect")
    if not copyright:
        found.append("no copyright: run upload")
    if not rights:
        found.append("no content rights declaration: run upload")
    found += [f"no {display} screenshots: run upload with its frames"
              for display in DISPLAYS.values() if not shots.get(display)]
    return found


def display(frame: str) -> str | None:
    """The screenshot set a frame of listing-screenshots.py's goes in, by its name.

    >>> display("01-ios-home.png"), display("07-ipad-terminal.png"), display("notes.png")
    ('APP_IPHONE_67', 'APP_IPAD_PRO_3GEN_129', None)
    """
    device = frame.split("-")[1] if frame.count("-") >= 2 else None
    return DISPLAYS.get(device)


def newest_build(builds: dict) -> tuple[dict, str] | None:
    """The newest valid, unexpired build and its version (its CFBundleShortVersionString), in a
    /v1/builds response that includes each build's preReleaseVersion.

    >>> def build(id, number, state, uploaded, expired=False):
    ...     return {"id": id, "relationships": {"preReleaseVersion": {"data": {"id": number}}},
    ...             "attributes": {"processingState": state, "uploadedDate": uploaded, "expired": expired}}
    >>> versions = [{"type": "preReleaseVersions", "id": "v1", "attributes": {"version": "0.21.0"}},
    ...             {"type": "preReleaseVersions", "id": "v2", "attributes": {"version": "0.22.0"}}]
    >>> response = {
    ...     "data": [build("old", "v1", "VALID", "2026-11-01T10:00:00-08:00"),
    ...              build("new", "v2", "VALID", "2026-11-02T10:00:00-08:00"),
    ...              build("processing", "v2", "PROCESSING", "2026-11-03T10:00:00-08:00"),
    ...              build("expired", "v2", "VALID", "2026-11-04T10:00:00-08:00", expired=True),
    ...              build("west", "v1", "VALID", "2026-11-02T12:00:00-08:00")],
    ...     "included": versions}
    >>> found, version = newest_build(response)
    >>> found["id"], version
    ('west', '0.21.0')
    >>> newest_build({"data": [build("processing", "v2", "PROCESSING", "2026-11-03T10:00:00-08:00")],
    ...               "included": versions}) is None
    True
    """
    versions = {i["id"]: i["attributes"]["version"] for i in builds.get("included", [])
                if i["type"] == "preReleaseVersions"}
    valid = [b for b in builds["data"]
             if b["attributes"]["processingState"] == "VALID" and not b["attributes"]["expired"]]
    if not valid:
        return None
    # Dates come with their offset, so they are compared as times, not as strings.
    newest = max(valid, key=lambda b: datetime.fromisoformat(b["attributes"]["uploadedDate"]))
    return newest, versions[newest["relationships"]["preReleaseVersion"]["data"]["id"]]


class Listing:
    """The app's editable version and app info, as the API names them."""

    def __init__(self, api: Api, listing: dict) -> None:
        self.api, self.listing = api, listing
        app, platform = listing["app"], listing["platform"]
        versions = api.get(f"/v1/apps/{app}/appStoreVersions?filter[platform]={platform}")["data"]
        self.version = editable(versions, "appStoreState")
        self.info = editable(api.get(f"/v1/apps/{app}/appInfos")["data"], "appStoreState")

    def version_localization(self) -> dict:
        path = f"/v1/appStoreVersions/{self.version['id']}/appStoreVersionLocalizations"
        found = localized(self.api, path)
        if found:
            return found
        return self.api.post("appStoreVersionLocalizations", {"locale": LOCALE},
                             {"appStoreVersion": to("appStoreVersions", self.version["id"])})

    def copy(self) -> None:
        copy = self.listing[LOCALE]
        self.api.patch("appStoreVersionLocalizations", self.version_localization()["id"], {
            "description": copy["description"],
            "keywords": copy["keywords"],
            "promotionalText": copy["promotional_text"],
            "supportUrl": copy["support_url"],
            "marketingUrl": copy["marketing_url"],
        })
        info = localized(self.api, f"/v1/appInfos/{self.info['id']}/appInfoLocalizations")
        if info is None:
            sys.exit(f"the app info has no {LOCALE} localization")
        self.api.patch("appInfoLocalizations", info["id"], {
            "name": copy["name"],
            "subtitle": copy["subtitle"],
            "privacyPolicyUrl": copy["privacy_policy_url"],
        })

    def categories(self) -> None:
        self.api.patch("appInfos", self.info["id"], relationships={
            "primaryCategory": to("appCategories", self.listing["primary_category"]),
            "secondaryCategory": to("appCategories", self.listing["secondary_category"]),
        })

    def rights(self) -> None:
        """The version's copyright and the app's content rights declaration."""
        self.version = self.api.patch("appStoreVersions", self.version["id"], {"copyright": self.listing["copyright"]})
        self.api.patch("apps", self.listing["app"], {"contentRightsDeclaration": self.listing["content_rights"]})

    def age_rating(self) -> None:
        declaration = self.api.get(f"/v1/appInfos/{self.info['id']}/ageRatingDeclaration")["data"]
        self.api.patch("ageRatingDeclarations", declaration["id"], self.listing["age_rating"])

    def review_detail(self) -> dict | None:
        return self.api.get(f"/v1/appStoreVersions/{self.version['id']}/appStoreReviewDetail")["data"]

    def review(self) -> None:
        """The App Review notes, and the contact when there is one."""
        detail = self.review_detail()
        attributes = {"notes": self.listing["review"]["notes"], "demoAccountRequired": False}
        person = contact(self.listing["review"], os.environ, detail and detail["attributes"])
        if person:
            attributes |= person
        if detail:
            # A change needs the contact filled in, which a new detail does not.
            if any(detail["attributes"].get(key) != value for key, value in attributes.items()):
                self.api.patch("appStoreReviewDetails", detail["id"], attributes)
        else:
            self.api.post("appStoreReviewDetails", attributes,
                          {"appStoreVersion": to("appStoreVersions", self.version["id"])})

    def shots(self) -> dict:
        """How many screenshots each of the version's sets holds, by its display type."""
        localization = self.version_localization()["id"]
        sets = self.api.get(f"/v1/appStoreVersionLocalizations/{localization}/appScreenshotSets")["data"]
        return {s["attributes"]["screenshotDisplayType"]:
                len(self.api.get(f"/v1/appScreenshotSets/{s['id']}/appScreenshots")["data"]) for s in sets}

    def submit(self) -> None:
        """Checks the version has all App Review needs, names it after the newest valid build,
        sets that build on it and submits it for review. It changes nothing until every check
        passes."""
        app, platform = self.listing["app"], self.listing["platform"]
        builds = self.api.get(f"/v1/builds?filter[app]={app}&filter[preReleaseVersion.platform]={platform}"
                              "&include=preReleaseVersion&sort=-uploadedDate&limit=50")
        found = newest_build(builds)
        if found is None:
            sys.exit("no valid processed build: upload one (upload-testflight.sh ios) "
                     "and wait for App Store Connect to process it")
        build, number = found
        detail = self.review_detail()
        person = contact(self.listing["review"], os.environ, detail and detail["attributes"])
        rights = self.api.get(f"/v1/apps/{app}")["data"]["attributes"].get("contentRightsDeclaration")
        missing = problems(person, self.version["attributes"].get("copyright"), rights, self.shots())
        if missing:
            sys.exit("cannot submit yet:\n" + "\n".join(f"- {problem}" for problem in missing))
        # Builds carry the herder release; the version takes the newest build's number.
        named = self.version["attributes"]["versionString"]
        if named != number:
            self.version = self.api.patch("appStoreVersions", self.version["id"], {"versionString": number})
            print(f"renamed version {named} to {number}")
        self.review()
        print(f"set the App Review notes and contact on {number}")
        self.api.patch("appStoreVersions", self.version["id"], relationships={"build": to("builds", build["id"])})
        print(f"set build {build['attributes']['version']} on {number}")
        # App Store Connect keeps one open submission per platform; one left from an earlier try
        # is reused.
        pending = self.api.get(f"/v1/reviewSubmissions?filter[app]={app}&filter[platform]={platform}"
                            "&filter[state]=READY_FOR_REVIEW")["data"]
        if pending:
            submission = pending[0]
            print(f"reusing review submission {submission['id']}")
        else:
            submission = self.api.post("reviewSubmissions", {"platform": platform}, {"app": to("apps", app)})
            print(f"created review submission {submission['id']}")
        items = self.api.get(f"/v1/reviewSubmissions/{submission['id']}/items?include=appStoreVersion")["data"]
        if not any((i["relationships"]["appStoreVersion"].get("data") or {}).get("id") == self.version["id"]
                   for i in items):
            self.api.post("reviewSubmissionItems", {}, {
                "reviewSubmission": to("reviewSubmissions", submission["id"]),
                "appStoreVersion": to("appStoreVersions", self.version["id"]),
            })
            print(f"added {number} to the submission")
        submitted = self.api.patch("reviewSubmissions", submission["id"], {"submitted": True})
        print(f"submitted {number} ({build['attributes']['version']}) for review: {submitted['attributes']['state']}")

    def screenshots(self, frames: Path) -> None:
        """Replaces the screenshots of each set `frames` has frames for with them, in the order of
        their names."""
        files = sorted(frames.glob("*.png"))
        if not files:
            sys.exit(f"no frames in {frames}")
        for kind in DISPLAYS.values():
            mine = [file for file in files if display(file.name) == kind]
            if mine:
                self.screenshot_set(kind, mine)

    def screenshot_set(self, kind: str, files: list[Path]) -> None:
        localization = self.version_localization()["id"]
        sets = self.api.get(f"/v1/appStoreVersionLocalizations/{localization}/appScreenshotSets")["data"]
        set = next((s for s in sets if s["attributes"]["screenshotDisplayType"] == kind), None)
        if set is None:
            set = self.api.post("appScreenshotSets", {"screenshotDisplayType": kind},
                                {"appStoreVersionLocalization": to("appStoreVersionLocalizations", localization)})
        for old in self.api.get(f"/v1/appScreenshotSets/{set['id']}/appScreenshots")["data"]:
            self.api.call("DELETE", f"/v1/appScreenshots/{old['id']}")
        ids = {self.upload(set["id"], file): file.name for file in files}
        self.api.call("PATCH", f"/v1/appScreenshotSets/{set['id']}/relationships/appScreenshots",
                      {"data": [{"type": "appScreenshots", "id": id} for id in ids]})
        # Apple processes each after its commit, which can take minutes; a frame it cannot take
        # fails here.
        pending = dict(ids)
        for _ in range(120):
            for id, name in list(pending.items()):
                state = self.api.get(f"/v1/appScreenshots/{id}")["data"]["attributes"]["assetDeliveryState"]
                if state["state"] == "FAILED":
                    sys.exit(f"{name} failed: {state.get('errors')}")
                if state["state"] == "COMPLETE":
                    print(f"processed {name}")
                    del pending[id]
            if not pending:
                return
            time.sleep(5)
        sys.exit(f"still processing: {', '.join(pending.values())}")

    def upload(self, set: str, file: Path) -> str:
        """Reserves a screenshot, uploads its parts where the reservation says, and commits it."""
        data = file.read_bytes()
        shot = self.api.post("appScreenshots", {"fileName": file.name, "fileSize": len(data)},
                             {"appScreenshotSet": to("appScreenshotSets", set)})
        for part in shot["attributes"]["uploadOperations"]:
            chunk = data[part["offset"]:part["offset"] + part["length"]]
            headers = {h["name"]: h["value"] for h in part["requestHeaders"]}
            request = urllib.request.Request(part["url"], data=chunk, method=part["method"], headers=headers)
            urllib.request.urlopen(request, timeout=120).close()
        self.api.patch("appScreenshots", shot["id"], {
            "uploaded": True, "sourceFileChecksum": hashlib.md5(data).hexdigest()})
        print(f"uploaded {file.name}")
        return shot["id"]

    def show(self) -> None:
        version, info = self.version, self.info
        print(f"version {version['attributes']['versionString']}: {version['attributes']['appStoreState']}")
        print("copyright:", version["attributes"].get("copyright"))
        print("contentRightsDeclaration:",
              self.api.get(f"/v1/apps/{self.listing['app']}")["data"]["attributes"].get("contentRightsDeclaration"))
        localization = self.version_localization()
        for key in ["description", "keywords", "promotionalText", "supportUrl", "marketingUrl"]:
            print(f"{key}: {localization['attributes'][key]}")
        names = localized(self.api, f"/v1/appInfos/{info['id']}/appInfoLocalizations")["attributes"]
        for key in ["name", "subtitle", "privacyPolicyUrl"]:
            print(f"{key}: {names[key]}")
        relations = self.api.get(f"/v1/appInfos/{info['id']}?include=primaryCategory,secondaryCategory")
        for key in ["primaryCategory", "secondaryCategory"]:
            print(f"{key}: {(relations['data']['relationships'][key].get('data') or {}).get('id')}")
        rating = self.api.get(f"/v1/appInfos/{info['id']}/ageRatingDeclaration")["data"]["attributes"]
        print("ageRatingDeclaration:", ", ".join(f"{k}={v}" for k, v in rating.items() if v is not None))
        print("appStoreAgeRating:", self.api.get(f"/v1/appInfos/{info['id']}")["data"]["attributes"]["appStoreAgeRating"])
        detail = self.api.get(f"/v1/appStoreVersions/{version['id']}/appStoreReviewDetail")["data"]
        print("review notes:", detail and detail["attributes"]["notes"])
        # Whether there is one, never who.
        saved = contact(self.listing["review"], os.environ, detail and detail["attributes"])
        print("review contact:", "set" if saved else "missing")
        sets = self.api.get(f"/v1/appStoreVersionLocalizations/{localization['id']}/appScreenshotSets")["data"]
        for set in sets:
            shots = self.api.get(f"/v1/appScreenshotSets/{set['id']}/appScreenshots")["data"]
            print(f"{set['attributes']['screenshotDisplayType']}:", ", ".join(
                f"{s['attributes']['fileName']} ({s['attributes']['assetDeliveryState']['state']})" for s in shots))


def main() -> None:
    command = sys.argv[1] if len(sys.argv) > 1 else ""
    if command == "get" and len(sys.argv) == 3:
        print(json.dumps(Api().get(sys.argv[2]), indent=2))
        return
    if command not in ("upload", "submit", "show") or len(sys.argv) != (3 if command == "upload" else 2):
        sys.exit(__doc__)
    listing = Listing(Api(), tomllib.loads((ROOT / "apple/listing/listing.toml").read_text()))
    if command == "upload":
        listing.copy()
        listing.categories()
        listing.age_rating()
        listing.rights()
        listing.review()
        listing.screenshots(Path(sys.argv[2]))
    if command == "submit":
        listing.submit()
        return
    listing.show()


if __name__ == "__main__":
    main()
