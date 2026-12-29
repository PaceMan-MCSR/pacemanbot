#!/usr/bin/env python3
"""Prune Discord's OpenAPI spec to the endpoints the bot uses.

Usage: tests/e2e/tools/update-discord-spec.py [COMMIT | path/to/openapi.json]

Downloads specs/openapi.json from github.com/discord/discord-api-spec at COMMIT
(default: the pin below), keeps the operations listed in KEEP plus every
component they reference, and writes tests/e2e/harness/discord/openapi.json.
"""
import json, pathlib, sys, urllib.request

COMMIT = "860a27080be053cf05dc1a7f810eec5e0631ef43"
KEEP = {
    "/gateway": ["get"],
    "/gateway/bot": ["get"],
    "/users/@me": ["get"],
    "/oauth2/applications/@me": ["get"],
    "/applications/{application_id}/guilds/{guild_id}/commands": ["put"],
    "/guilds/{guild_id}/channels": ["get"],
    "/guilds/{guild_id}/roles": ["get", "post"],
    "/guilds/{guild_id}/roles/{role_id}": ["delete", "patch"],
    "/guilds/{guild_id}/members/{user_id}": ["get", "patch"],
    "/guilds/{guild_id}/members/{user_id}/roles/{role_id}": ["put", "delete"],
    "/channels/{channel_id}": ["get"],
    "/channels/{channel_id}/messages": ["get", "post"],
    "/channels/{channel_id}/messages/{message_id}": ["get", "patch", "delete"],
    "/interactions/{interaction_id}/{interaction_token}/callback": ["post"],
    # Interaction followups use the webhook routes with application_id/token.
    "/webhooks/{webhook_id}/{webhook_token}": ["post"],
    "/webhooks/{webhook_id}/{webhook_token}/messages/@original": ["get", "patch"],
}

arg = sys.argv[1] if len(sys.argv) > 1 else COMMIT
if pathlib.Path(arg).is_file():
    spec, source = json.loads(pathlib.Path(arg).read_text()), COMMIT
else:
    url = f"https://raw.githubusercontent.com/discord/discord-api-spec/{arg}/specs/openapi.json"
    spec, source = json.load(urllib.request.urlopen(url)), arg

paths = {}
for path, methods in KEEP.items():
    item = spec["paths"][path]
    paths[path] = {k: v for k, v in item.items() if k in methods or k == "parameters"}
    missing = set(methods) - item.keys()
    assert not missing, f"{path} lacks {missing}"

components, todo = {}, [paths]
while todo:
    node = todo.pop()
    if isinstance(node, dict):
        ref = node.get("$ref")
        if isinstance(ref, str) and ref.startswith("#/components/"):
            kind, name = ref.split("/")[2:4]
            if name not in components.setdefault(kind, {}):
                components[kind][name] = spec["components"][kind][name]
                todo.append(components[kind][name])
        todo.extend(node.values())
    elif isinstance(node, list):
        todo.extend(node)
for kind in ("securitySchemes",):  # referenced by name from `security`, not $ref
    components[kind] = spec["components"][kind]

info = dict(spec["info"], **{"x-source": f"https://github.com/discord/discord-api-spec/blob/{source}/specs/openapi.json"})
out = {"openapi": spec["openapi"], "info": info, "paths": paths,
       "components": {k: dict(sorted(v.items())) for k, v in sorted(components.items())}}
dest = pathlib.Path(__file__).resolve().parents[1] / "harness/discord/openapi.json"
dest.write_text(json.dumps(out, indent=1, ensure_ascii=False) + "\n")
print(f"{dest}: {len(paths)} paths, {sum(map(len, components.values()))} components, {dest.stat().st_size} bytes")
