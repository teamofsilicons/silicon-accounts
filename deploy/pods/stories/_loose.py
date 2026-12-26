"""What some calls don't check yet, or answer with a success that says nothing."""

from contextlib import contextmanager


@contextmanager
def loose(t, call, *fields, paths=()):
    """Leaves out some of the checks that a wrong request is refused:

    - `fields`: the backend takes a value of a wrong type here for a field that was left out
    - `paths`: a wrong value here gets a success that says nothing; the story shows that"""
    known = t.api.calls[call]
    parameters = known["parameters"]
    known["parameters"] = [p for p in parameters if p["in"] != "path" or p["name"] not in paths]
    body = t.api.at(t.api.at(known["requestBody"])["content"]["application/json"]["schema"])["properties"] if fields else {}
    before = {name: body[name] for name in fields}
    body.update(dict.fromkeys(fields, {}))
    try:
        yield
    finally:
        known["parameters"] = parameters
        body.update(before)
