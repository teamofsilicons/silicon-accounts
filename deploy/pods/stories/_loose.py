"""What some calls don't check yet."""

from contextlib import contextmanager


@contextmanager
def loose(t, call, *fields, empty_list=False):
    """The backend takes a value of a wrong type in these fields for a field that was left out, so
    the check that every wrong type is refused skips them. `empty_list`: it also takes `[]` for `{}`."""
    schema = t.api.at(t.api.at(t.api.calls[call]["requestBody"])["content"]["application/json"]["schema"])
    before = {name: schema["properties"][name] for name in fields}, schema.get("type")
    schema["properties"].update(dict.fromkeys(fields, {}))
    if empty_list:
        schema["type"] = ["object", "array"]
    try:
        yield
    finally:
        schema["properties"].update(before[0])
        schema["type"] = before[1]
