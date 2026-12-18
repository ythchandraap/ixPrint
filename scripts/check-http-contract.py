"""Validate the HTTP examples and exercise version negotiation without printing."""

import json
from pathlib import Path

import yaml
from jsonschema import Draft202012Validator
from openapi_spec_validator import validate

DOCS = Path(__file__).resolve().parents[1] / "docs/integrations"
fixtures = json.loads((DOCS / "http-fixtures.json").read_text())


def schema_for(spec, media):
    return Draft202012Validator({"components": spec["components"], **media["schema"]})


def load(name):
    spec = yaml.safe_load((DOCS / name).read_text())
    validate(spec)
    for path in spec["paths"].values():
        for operation in path.values():
            bodies = [operation.get("requestBody", {}), *operation["responses"].values()]
            for body in bodies:
                for media in body.get("content", {}).values():
                    if "example" in media:
                        schema_for(spec, media).validate(media["example"])
    return spec


legacy = load("openapi.yaml")
v2 = load("openapi-v2.yaml")


def json_media(body):
    return body["content"]["application/json"]


def check_requests():
    for spec, name, paths in [
        (legacy, "legacy", ["/print", "/preflight"]),
        (v2, "v2", ["/v2/jobs", "/v2/preflight", "/v2/preview"]),
    ]:
        for path in paths:
            body = spec["paths"][path]["post"]["requestBody"]
            schema_for(spec, json_media(body)).validate(fixtures[name]["request"])

    def response(path, status):
        return json_media(legacy["paths"][path]["post"]["responses"][status])

    schema_for(legacy, response("/preflight", "200")).validate(fixtures["legacy"]["preflight"])
    assert sorted(response("/print", "200")["schema"]["required"]) == fixtures["legacy"]["submissionKeys"]
    jobs = v2["paths"]["/v2/jobs"]["post"]
    assert jobs["parameters"] == [{"$ref": "#/components/parameters/Key"}]
    assert v2["components"]["parameters"]["Key"]["required"]
    for status, payload in fixtures["v2"]["errors"]:
        error = jobs["responses"][str(status)]
        if "$ref" in error:
            error = v2["components"]["responses"][error["$ref"].split("/")[-1]]
        schema_for(v2, json_media(error)).validate(payload)
    validator = schema_for(v2, json_media(jobs["requestBody"]))
    simulation = fixtures["v2"]["request"] | {"simulate": True}
    assert not validator.is_valid(simulation)
    for path in ("/v2/preflight", "/v2/preview"):
        body = v2["paths"][path]["post"]["requestBody"]
        preview = schema_for(v2, json_media(body))
        preview.validate(simulation)
        assert not preview.is_valid(simulation | {"simulate": False})
    for invalid in [{"revision": "latest"}, {"data": []}, {"settings": {"copies": 0}}]:
        assert not validator.is_valid(fixtures["v2"]["request"] | invalid)


def negotiate(get, *, configured_legacy):
    """Reference policy for an already trusted bridge, never a print retry."""
    try:
        status, body = get("/v2/capabilities")
    except TimeoutError:
        return None
    if status == 200:
        discovery = v2["paths"]["/v2/capabilities"]["get"]["responses"]["200"]
        if schema_for(v2, json_media(discovery)).is_valid(body) and "jobs" in body["features"]:
            return "/v2/jobs"
    if configured_legacy and status == 404 and body == "":
        return "/print"
    return None


def check_negotiation():
    def legacy_stub(path):
        assert path == "/v2/capabilities"
        return 404, ""

    def timeout(path):
        raise TimeoutError(path)

    assert negotiate(legacy_stub, configured_legacy=True) == "/print"
    assert negotiate(legacy_stub, configured_legacy=False) is None
    assert negotiate(timeout, configured_legacy=True) is None
    for reply in [*fixtures["v2"]["errors"], (404, "proxy"), (500, ""), (200, {})]:
        assert negotiate(lambda _: reply, configured_legacy=True) is None
    discovery = (200, {"protocol": 2, "features": ["jobs"]})
    assert negotiate(lambda _: discovery, configured_legacy=True) == "/v2/jobs"
    old_body = legacy["paths"]["/print"]["post"]["requestBody"]
    assert not schema_for(legacy, json_media(old_body)).is_valid(fixtures["v2"]["request"])


check_requests()
check_negotiation()
print("OpenAPI, payload fixtures and version negotiation passed")
