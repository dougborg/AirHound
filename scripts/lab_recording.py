"""Read-only aggregate checks for ordered AirHound service record pages."""

import re


def _fresh(location):
    if not isinstance(location, dict):
        return False
    for key in ("schema_version", "fix_age_ms", "host_fix_age_ms", "max_age_ms"):
        if type(location.get(key)) is not int:
            return False
    return (
        location["schema_version"] == 1
        and location.get("source") == "gpsd"
        and location.get("position_of") == "receiver_rig"
        and location.get("association") == "host_processing_time"
        and location.get("horizontal_datum") == "WGS84"
        and location.get("coordinate_units") == "degrees"
        and location.get("capture_time_synchronized") is False
        and type(location.get("latitude")) in (int, float)
        and type(location.get("longitude")) in (int, float)
        and -90 <= location["latitude"] <= 90
        and -180 <= location["longitude"] <= 180
        and location["max_age_ms"] == 5000
        and 0 <= location["fix_age_ms"] <= 5000
        and 0 <= location["host_fix_age_ms"] <= 5000
    )


def _check_keys(source, kind):
    if not isinstance(source, str) or not re.fullmatch(r"[a-zA-Z0-9_.-]{1,64}", source):
        raise ValueError("invalid source ID")
    if not isinstance(kind, str) or not re.fullmatch(r"[a-z0-9_]{1,128}", kind):
        raise ValueError("invalid record kind")


def _count(summary, row):
    source, kind, payload = row.get("source_id"), row.get("kind"), row.get("payload")
    _check_keys(source, kind)
    if not isinstance(payload, dict) or payload.get("type") != kind:
        raise ValueError("invalid record payload")

    sources = summary["sources"]
    if source not in sources:
        sources[source] = dict(kinds={}, observations=0, fresh=0, missing_initial=0,
                               missing_after=0, stale=0)
    stats = sources[source]
    counts = stats["kinds"]
    counts[kind] = counts.get(kind, 0) + 1
    summary["records"] += 1
    if not kind.endswith("_observation"):
        return

    summary["observations"] += 1
    stats["observations"] += 1
    location = payload.get("receiver_location")
    if location is None:
        stats["missing_after" if stats["fresh"] else "missing_initial"] += 1
    else:
        stats["fresh" if _fresh(location) else "stale"] += 1


def summarize(pages, *, start=0):
    """Stream one phase, including repeated polls. Finish at a complete page.

    Cursors are database-wide IDs, so a run can legitimately skip numbers.
    Only source IDs, kinds, counts and cursor boundaries leave this function.
    Invalid location values count as stale, never as initial acquisition.
    """
    if type(start) is not int or start < 0:
        raise ValueError("invalid starting cursor")
    summary = dict(records=0, observations=0, first_cursor=None, next_after=start, sources={})
    more = None
    for page in pages:
        if not isinstance(page, dict) or not isinstance(page.get("records"), list):
            raise ValueError("invalid record page")
        if more and not page["records"]:
            raise ValueError("empty page after has_more")
        more = page.get("has_more")
        if type(more) is not bool or (more and not page["records"]):
            raise ValueError("invalid pagination")
        for row in page["records"]:
            cursor = row.get("cursor") if isinstance(row, dict) else None
            if type(cursor) is not int or cursor <= summary["next_after"]:
                raise ValueError("record cursors must increase")
            if summary["first_cursor"] is None:
                summary["first_cursor"] = cursor
            summary["next_after"] = cursor
            _count(summary, row)
        if type(page.get("next_after")) is not int or page["next_after"] != summary["next_after"]:
            raise ValueError("inconsistent next_after")
    if more is not False:
        raise ValueError("missing or incomplete record pages")
    return summary


def _number(value):
    if type(value) is not int or value < 0:
        raise ValueError("invalid summary count or cursor")
    return value


def _validate_summary(summary):
    if not isinstance(summary, dict) or not isinstance(summary.get("sources"), dict):
        raise ValueError("invalid summary")
    records = observations = 0
    for source, stats in summary["sources"].items():
        if not isinstance(stats, dict) or not isinstance(stats.get("kinds"), dict) or not stats["kinds"]:
            raise ValueError("invalid source counts")
        actual = 0
        for kind, count in stats["kinds"].items():
            _check_keys(source, kind)
            records += _number(count)
            if kind.endswith("_observation"):
                actual += count
        fixes = sum(_number(stats.get(k)) for k in ("fresh", "missing_initial", "missing_after", "stale"))
        if actual != _number(stats.get("observations")) or actual != fixes:
            raise ValueError("inconsistent source observations")
        observations += actual
    if records != _number(summary.get("records")) or observations != _number(summary.get("observations")):
        raise ValueError("inconsistent summary totals")
    first, last = summary.get("first_cursor"), _number(summary.get("next_after"))
    if not records:
        if "first_cursor" not in summary or first is not None:
            raise ValueError("unexpected first cursor for empty phase")
    elif not _number(first) or last - first + 1 < records or (records == 1 and first != last):
        raise ValueError("invalid phase cursor bounds")


def verify_lifecycle(before, paused, resumed, expected):
    """Raise ValueError for inconsistent phases, missing radios or GNSS gaps.

    expected maps each receiver ID to its required observation kinds. Session
    events and receiver diagnostics may still be persisted during pause.
    """
    if not isinstance(expected, dict) or not expected:
        raise ValueError("missing expected receivers")
    for summary in (before, paused, resumed):
        _validate_summary(summary)
    for previous, current in ((before, paused), (paused, resumed)):
        first = current["first_cursor"]
        if first is None:
            if current["next_after"] != previous["next_after"]:
                raise ValueError("cursor changed without records")
        elif first <= previous["next_after"]:
            raise ValueError("overlapping phase cursors")
    # Legacy sightings are not GPS-enriched observations, but still violate
    # a settled pause. Unassociated producer evidence can continue to arrive.
    if paused["observations"] or any(
        stats["kinds"].get(kind) for stats in paused["sources"].values()
        for kind in ("wifi", "ble", "drone")
    ):
        raise ValueError("observations continued while paused")

    for phase, summary in (("before", before), ("resumed", resumed)):
        sources = summary["sources"]
        for source, stats in sources.items():
            if stats["observations"] and source not in expected:
                raise ValueError(f"{phase}: unexpected observation source")
        for source, kinds in expected.items():
            if not isinstance(kinds, list) or not kinds:
                raise ValueError("missing expected observation kinds")
            stats = sources.get(source)
            for kind in kinds:
                if not isinstance(kind, str) or not kind.endswith("_observation"):
                    raise ValueError("expected an observation kind")
                if not stats or not stats["kinds"].get(kind):
                    raise ValueError(f"{phase}: missing {kind} for {source}")
            if (not stats["fresh"] or stats["stale"] or stats["missing_after"]
                    or (phase == "resumed" and stats["missing_initial"])):
                raise ValueError(f"{phase}: missing, invalid or stale GNSS for {source}")
