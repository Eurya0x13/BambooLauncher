#!/usr/bin/env python3
"""Serve test data matching the CurseForge API and open an isolated launcher."""

import argparse
import gzip
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
from threading import Thread
from urllib.parse import parse_qs, urlsplit
from zipfile import ZIP_DEFLATED, ZipFile


def archive(entries):
    output = io.BytesIO()
    with ZipFile(output, "w", ZIP_DEFLATED) as zip_file:
        for name, content in entries.items():
            zip_file.writestr(name, content)
    return output.getvalue()


def manifest(game, loaders, files):
    return json.dumps({
        "manifestType": "minecraftModpack",
        "manifestVersion": 1,
        "minecraft": {"version": game, "modLoaders": loaders},
        "overrides": "overrides",
        "files": files,
    })


def dependency(project, file, required=True):
    return {"projectID": project, "fileID": file, "required": required}


def release(project, file, name, filename, game, contents, loader=None):
    loaders = {1: "Forge", 4: "Fabric", 5: "Quilt", 6: "NeoForge"}

    return {
        "id": file,
        "modId": project,
        "displayName": name,
        "fileName": filename,
        "fileDate": "2026-01-01T00:00:00Z",
        "fileLength": len(contents),
        "gameVersions": [game] + ([loaders[loader]] if loader else []),
        "hashes": [{"algo": 1, "value": hashlib.sha1(contents).hexdigest()}],
        "isAvailable": True,
        "downloadUrl": None,
        "releaseType": 1,
    }


def fabric_mod(mod_id, title):
    return archive({"fabric.mod.json": json.dumps({
        "schemaVersion": 1, "id": mod_id, "version": "1.0.0", "name": title,
        "environment": "client",
    })})


def java_level(name):
    def string(value):
        raw = value.encode()
        return struct.pack(">H", len(raw)) + raw

    return gzip.compress(
        b"\x0a\x00\x00\x0a" + string("Data")
        + b"\x03" + string("DataVersion") + struct.pack(">i", 3465)
        + b"\x08" + string("LevelName") + string(name)
        + b"\x00\x00",
        mtime=0,
    )


class Catalog:
    def __init__(self):
        self.categories = {
            class_id: {"id": 9000301 + index, "name": label, "isClass": False}
            for index, (class_id, label) in enumerate([
                (4471, "预览整合包"), (6, "预览模组"), (12, "预览材质包"),
                (6552, "预览光影"), (6945, "预览数据包"), (17, "预览地图"),
            ])
        }
        self.projects = {}
        self.files = {}
        self.blobs = {}
        self.game_indexes = {}

        sample_mod = fabric_mod("bamboo_preview", "Bamboo Preview Mod")
        fabric_pack = archive({
            "manifest.json": manifest(
                "1.20.1",
                [{"id": "fabric-0.16.14", "primary": True}],
                [dependency(9000103, 9000203), dependency(9000199, 9000299, False)],
            ),
            "overrides/config/bamboo-preview.toml": 'source = "curseforge-preview"\n',
        })
        vanilla_pack = archive({
            "manifest.json": manifest("1.20.4", [], []),
            "overrides/config/bamboo-preview.toml": 'source = "curseforge-preview"\n',
        })

        self.add(9000101, 9000201, "竹林预览整合包", "Fabric 与示例模组", 4471,
                 "bamboo-preview-fabric.zip", "1.20.1", fabric_pack, 4)
        self.add(9000102, 9000202, "原版预览整合包", "原版与示例配置", 4471,
                 "bamboo-preview-vanilla.zip", "1.20.4", vanilla_pack)
        self.add(9000103, 9000203, "Bamboo Preview Mod", "", 6,
                 "bamboo-preview-1.0.0.jar", "1.20.1", sample_mod, 4)
        server_pack = archive({"server.properties": "motd=Bamboo Preview\n"})
        self.files[9000204] = release(
            9000101, 9000204, "Server ZIP", "bamboo-preview-server.zip",
            "1.20.1", server_pack, 4,
        ) | {"isServerPack": True, "fileDate": "2026-01-02T00:00:00Z"}
        self.game_indexes[9000204] = self.game_indexes[9000201]
        self.blobs[9000204] = server_pack

        self.add(9000105, 9000205, "竹林工具预览", "含一个必需依赖的 Fabric 模组", 6,
                 "bamboo-tools-1.0.0.jar", "1.20.1", fabric_mod("bamboo_tools", "Bamboo Tools"), 4)
        self.files[9000205]["dependencies"] = [
            {"modId": 9000109, "relationType": 3}, {"modId": 9000199, "relationType": 2},
        ]
        pack_meta = json.dumps({"pack": {"pack_format": 15, "description": "Bamboo Preview"}})
        self.add(9000106, 9000206, "竹林材质预览", "示例 Java 版资源包", 12,
                 "bamboo-textures.zip", "1.20.1", archive({"pack.mcmeta": pack_meta}))
        self.add(9000107, 9000207, "竹林光影预览", "Iris 和 OptiFine 光影示例", 6552,
                 "bamboo-shaders.zip", "1.20.1", archive({"shaders/shaders.properties": ""}))
        self.files[9000207]["gameVersions"].extend(["Iris", "OptiFine"])
        self.add(9000108, 9000208, "竹林数据预览", "可下载到实例或指定存档", 6945,
                 "bamboo-data.zip", "1.20.1", archive({
                     "pack.mcmeta": pack_meta,
                     "data/bamboo/functions/example.mcfunction": "say Bamboo Preview\n",
                 }))
        self.add(9000109, 9000209, "竹林工具依赖", "竹林工具需要的示例库", 6,
                 "bamboo-library-1.0.0.jar", "1.20.1",
                 fabric_mod("bamboo_library", "Bamboo Library"), 4)
        self.add(9000110, 9000210, "竹林地图预览", "可导入的 Java 版示例世界", 17,
                 "bamboo-world.zip", "1.20.1", archive({"竹林地图/level.dat": java_level("竹林地图")}))

    def add(self, project, file, name, summary, class_id, filename, game, contents, loader=None):
        index = {"gameVersion": game, "modLoader": loader}
        self.projects[project] = {
            "id": project,
            "name": name,
            "summary": summary,
            "classId": class_id,
            "authors": [
                {"id": 9000401, "name": "竹林工作室"},
                {"id": 9000402, "name": "Bamboo Preview"},
            ],
            "downloadCount": 12480,
            "categories": [self.categories[class_id]],
            "allowModDistribution": True,
            "isAvailable": True,
            "latestFilesIndexes": [index],
        }
        self.game_indexes[file] = index
        self.files[file] = release(project, file, name + " 1.0", filename, game, contents, loader)
        self.blobs[file] = contents


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.reject_key():
            return

        parsed = urlsplit(self.path)
        path = parsed.path.strip("/").split("/")
        params = {key: values[0] for key, values in parse_qs(parsed.query).items()}
        catalog = self.server.catalog

        try:
            match path:
                case ["v1", "categories"] if params.get("gameId") == "432":
                    category = catalog.categories.get(int(params.get("classId", "0")))
                    self.data([category] if category is not None else [])
                case ["v1", "mods", "search"] if params.get("gameId") == "432":
                    self.page(self.search(params), params)
                case ["v1", "mods", project, "description"] if int(project) in catalog.projects:
                    item = catalog.projects[int(project)]
                    self.data(f"<h2>{item['name']}</h2><p>{item['summary']}</p>")
                case ["v1", "mods", project, "files"]:
                    files = [
                        file for file in catalog.files.values()
                        if file["modId"] == int(project)
                                and self.matches(catalog.game_indexes[file["id"]], params)]
                    self.page(files, params)
                case ["v1", "mods", project, "files", file_id, "download-url"]:
                    file = catalog.files.get(int(file_id))
                    if file and file["modId"] == int(project):
                        self.data(f"{self.server.origin}/blobs/{file_id}")
                    else:
                        self.send_error(404)
                case ["v1", "mods", project] if int(project) in catalog.projects:
                    self.data(catalog.projects[int(project)])
                case ["blobs", file_id] if int(file_id) in catalog.blobs:
                    self.send_bytes(catalog.blobs[int(file_id)], "application/octet-stream")
                case _:
                    self.send_error(404)
        except ValueError:
            self.send_error(400)

    def do_POST(self):
        if self.reject_key():
            return

        try:
            size = int(self.headers.get("Content-Length", "0"))
            if not 0 < size <= 32768:
                raise ValueError

            payload = json.loads(self.rfile.read(size))
            match self.path:
                case "/v1/mods/files":
                    self.data(self.batch(self.server.catalog.files, payload["fileIds"]))
                case "/v1/mods":
                    self.data(self.batch(self.server.catalog.projects, payload["modIds"]))
                case _:
                    self.send_error(404)
        except (ValueError, TypeError, KeyError):
            self.send_error(400)

    @staticmethod
    def batch(entries, ids):
        if not isinstance(ids, list) or len(ids) > 50:
            raise ValueError
        return [entries[file_id] for file_id in ids if file_id in entries]

    @staticmethod
    def matches(index, params):
        game, loader = params.get("gameVersion"), params.get("modLoaderType")
        if loader is not None and game is None:
            raise ValueError

        return (game is None or game == index["gameVersion"]) and (
            loader is None or int(loader) == index["modLoader"]
        )

    def search(self, params):
        query = params.get("searchFilter", "").casefold()
        category = params.get("categoryId")
        class_id = int(params.get("classId", "0"))

        return [
            project for project in self.server.catalog.projects.values()
            if project["classId"] == class_id
            and (query in project["name"].casefold() or query in project["summary"].casefold())
            and (category is None
                    or any(int(category) == value["id"] for value in project["categories"]))
            and any(self.matches(index, params) for index in project["latestFilesIndexes"])]

    def reject_key(self):
        if "x-api-key" not in self.headers:
            return False
        self.send_error(400, "Preview requests do not use API keys")
        return True

    def page(self, entries, params):
        start, size = int(params.get("index", 0)), int(params.get("pageSize", 20))
        if not (0 < size <= 50 and 0 <= start <= 10000 - size):
            raise ValueError

        selected = entries[start:start + size]
        self.data(selected, pagination={
            "index": start,
            "pageSize": size,
            "resultCount": len(selected),
            "totalCount": len(entries),
        })

    def data(self, data, **extra):
        self.send_bytes(json.dumps({"data": data, **extra}).encode(), "application/json")

    def send_bytes(self, body, content_type):
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def server():
    local = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    local.catalog = Catalog()
    local.origin = f"http://127.0.0.1:{local.server_port}"
    return local


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    root = Path(__file__).resolve().parents[2]
    filename = "bamboo-launcher.exe" if os.name == "nt" else "bamboo-launcher"

    parser.add_argument("--binary", type=Path, default=root / "target" / "release" / filename)
    parser.add_argument("--serve", action="store_true", help="only start the local API")
    args = parser.parse_args()
    if not args.serve and not args.binary.is_file():
        parser.error("Build the launcher with cargo build --release or pass --binary.")

    with server() as local:
        print(local.origin, flush=True)

        if args.serve:
            local.serve_forever()
            return 0

        thread = Thread(target=local.serve_forever, daemon=True)
        thread.start()

        try:
            with tempfile.TemporaryDirectory(prefix="bamboo-curseforge-") as data:
                env = os.environ.copy()
                env.pop("CURSEFORGE_API_KEY", None)
                env["BAMBOO_CURSEFORGE_PREVIEW"] = local.origin
                env["BAMBOO_CURSEFORGE_PREVIEW_DATA"] = data
                return subprocess.run([args.binary.resolve()], env=env, check=False).returncode
        finally:
            local.shutdown()
            thread.join()


if __name__ == "__main__":
    raise SystemExit(main())
