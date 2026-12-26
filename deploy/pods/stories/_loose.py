"""What some calls don't check yet, or answer with a success that says nothing."""

from contextlib import contextmanager


@contextmanager
def loose(t, call, *fields, paths=(), empty_list=False):
    """Leaves out some of the checks that a wrong request is refused:

    - `fields`: the backend takes a value of a wrong type here for a field that was left out
    - `paths`: a wrong value here gets a success that says nothing; the story shows that
    - `empty_list`: the backend also takes `[]` for `{}`"""
    known = t.api.calls[call]
    parameters = known["parameters"]
    known["parameters"] = [p for p in parameters if p["in"] != "path" or p["name"] not in paths]
    schema, before = {"properties": {}}, {}
    if fields or empty_list:
        schema = t.api.at(t.api.at(known["requestBody"])["content"]["application/json"]["schema"])
        before = {name: schema["properties"][name] for name in fields}
    kind = schema.get("type")
    schema["properties"].update(dict.fromkeys(fields, {}))
    if empty_list:
        schema["type"] = ["object", "array"]
    try:
        yield
    finally:
        known["parameters"], schema["type"] = parameters, kind
        schema["properties"].update(before)
