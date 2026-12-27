"""Exercise Xsource over real MCP stdio with the Python standard library."""
import argparse
import base64
import json
import math
from pathlib import Path
import struct
import shutil
import subprocess
from tempfile import TemporaryDirectory
import threading

ROOT = Path(__file__).resolve().parents[1]
CHAMBER = ROOT / "examples/test_chamber.vmf"


class Client:
    def __init__(self, exe, root):
        self.counter = 0
        self.proc = subprocess.Popen(
            [exe, "--root", root, "--scene", CHAMBER],
            cwd=ROOT, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            encoding="utf-8", bufsize=1,
        )

    def request(self, method, params, notify=False):
        self.counter += 1
        data = {"jsonrpc": "2.0", "method": method, "params": params}
        if not notify:
            data["id"] = self.counter
        self.proc.stdin.write(json.dumps(data) + "\n")
        self.proc.stdin.flush()
        if notify:
            return
        timer = threading.Timer(180, self.proc.kill)
        timer.start()
        try:
            while True:
                line = self.proc.stdout.readline()
                if not line:
                    raise RuntimeError(f"No response to {method}")
                msg = json.loads(line)
                assert msg["jsonrpc"] == "2.0"
                if "id" not in msg and "method" in msg:
                    continue
                assert msg["id"] == self.counter, msg
                return msg
        finally:
            timer.cancel()

    def start(self):
        init = self.request("initialize", {
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "xsource-smoke", "version": "1"},
        })["result"]
        assert init["serverInfo"]["name"] == "xsource-mcp"
        self.request("notifications/initialized", {}, notify=True)
        assert self.request("ping", {})["result"] == {}
        tools = self.request("tools/list", {})["result"]["tools"]
        assert all(t["inputSchema"]["type"] == "object" for t in tools)
        names = {t["name"] for t in tools}
        assert {"scene_info", "scene_open", "object_list", "object_transform",
                "view_set", "terrain_sample", "simulation_step", "simulation_stop",
                "scene_render", "scene_save", "scene_undo"} <= names, names
        print("MCP", init["protocolVersion"], len(names), "tools", flush=True)
        return tools

    def call(self, name, *, error=False, frame=None, **args):
        reply = self.request("tools/call", {"name": name, "arguments": args})
        if error:
            assert "error" in reply or reply["result"].get("isError"), reply
            return
        result = reply["result"]
        assert not result.get("isError"), result["content"]
        data = result["structuredContent"]
        assert json.loads(result["content"][0]["text"]) == data
        if frame is not None:
            image = result["content"][1]
            assert image["type"] == "image" and image["mimeType"] == "image/png"
            png = base64.b64decode(image["data"], validate=True)
            assert png[:8] == b"\x89PNG\r\n\x1a\n"
            assert list(struct.unpack(">II", png[16:24])) == data["output"]
            assert data["output"] == [args["width"], args["height"]]
            with frame.open("xb") as file:
                file.write(png)
            print(frame.name, data["output"], data["upscale"], data["triangles"], flush=True)
        return data

    def close(self):
        try:
            self.proc.stdin.close()
            assert self.proc.wait(timeout=15) == 0
            assert not self.proc.stdout.read().strip()
        finally:
            if self.proc.poll() is None:
                self.proc.kill()
                self.proc.wait()
            self.proc.stdout.close()


def check_editor(call, root):
    initial = call("scene_info")
    assert initial["mode"] == "edit"
    call("scene_save", path="../escape.xscene", error=True)
    call("scene_open", source="local", path="extra.vmf", error=True)
    call("scene_open", source="forest", span_m=5, error=True)
    call("view_set", pitch_deg=90, error=True)
    call("scene_render", width=8192, error=True)
    call("simulation_step", ticks=0, error=True)
    assert call("scene_info") == initial
    door = call("object_list", filter="Door", limit=1)["objects"][0]
    call("object_transform", id=door["id"], position_m=[1, 2, 3])
    item = call("object_list", id=door["id"])["objects"][0]
    assert math.dist(item["position_m"], [1, 2, 3]) < 0.0001
    call("scene_undo")
    assert call("object_list", id=door["id"])["objects"] == [door]
    chamber = call("scene_open", source="chamber")
    assert call("scene_open", source="local") == chamber
    call("scene_open", source="forest", landmark="surf", span_m=1024)
    call("view_set", sun_deg=43, weather="rain")
    saved = call("scene_save")
    file = root / saved["relative_path"]
    assert saved["verified"] and file.is_file()
    assert file.resolve().is_relative_to((root / ".local/mcp").resolve())
    call("scene_open", source="copy", copy_id=saved["copy_id"])
    assert call("scene_info")["world"]["weather"] == "rain"
    call("simulation_step", ticks=8, action="surge")
    assert call("terrain_sample", limit=0)["local_solver"]
    call("scene_save", error=True)
    call("simulation_stop")
    call("scene_open", source="beach")
    assert call("simulation_step", ticks=4, action="surge")["simulation"]["water_m3"] > 0
    assert "foam" in call("terrain_sample", xy_m=[0, 0])["water"]
    call("simulation_stop")


def check_tree(call, frames):
    # Forest bookmark, same camera for both frames. Aim the player
    # independently, using only the actual geometry returned by the tool.
    initial = call("scene_open", source="forest", seed=731, span_m=1024)
    assert initial["world"]["layout"] == "valley4"
    eye = initial["camera"]["position_m"]
    call("view_set", position_m=[132, 40.5, 26.3], target_m=[123, 48.5, 27.7],
         sun_deg=58, fov_deg=64)
    call("simulation_step", ticks=2)
    trees = call("terrain_sample", xy_m=eye[:2], radius_m=20, trees_only=True)
    tree = next(t for t in trees["objects"]["nearest"] if t["radius_m"] > 0.082)
    base = tree["position_m"]

    def aim():
        return math.degrees(math.atan2(base[1] - eye[1], base[0] - eye[0]))

    def sample():
        found = call("terrain_sample", xy_m=base[:2], radius_m=42, object_id=tree["id"])
        assert found["objects"]["matched"] == 1
        return found["objects"]["nearest"][0]

    def capture(name):
        if frames:
            return call("scene_render", frame=frames / f"{name}.png",
                        width=1280, height=720, upscale="native", editor_camera=True)

    for _ in range(10):
        player = call("simulation_step", ticks=7, yaw_deg=aim(), pitch_deg=8,
                      forward=1)["simulation"]
        eye = player["feet_m"]
        if player["forest"]["focus_id"] == tree["id"] and math.dist(eye, base) < 1.9:
            break
    before = sample()
    assert before["active_collider"] and before["cut"] == 0
    first = capture("standing")
    ticks = player["ticks"]
    for _ in range(7):
        player = call("simulation_step", ticks=240, yaw_deg=aim(), pitch_deg=8,
                      action="press")["simulation"]
        if sample()["moved"]:
            break
    assert sample()["moved"], "The trunk was not released"
    call("simulation_step", ticks=180)
    after = sample()
    second = capture("felled")
    if frames:
        assert first["camera"] == second["camera"]
        assert (frames / "standing.png").read_bytes() != (frames / "felled.png").read_bytes()
    assert after["moved"] and after["rotation_xyzw"] is not None
    assert math.dist(after["position_m"], base) > 0.01
    print("tree", tree["id"], "ticks", ticks, "->", player["ticks"] + 180,
          "displacement_m", round(math.dist(after["position_m"], base), 3))
    assert call("simulation_stop")["mode"] == "edit"
    restored = sample()
    assert restored["position_m"] == base and not restored["moved"]


def main():
    if not __debug__:
        raise RuntimeError("Run without -O so assertions are enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("server", type=Path, help="Path to xsource-mcp")
    parser.add_argument("--render", type=Path, help="Save a pair of PNGs in a new directory")
    args = parser.parse_args()
    if args.render:
        args.render.mkdir(parents=True, exist_ok=False)
    with TemporaryDirectory(prefix="xsource-mcp-") as directory:
        root = Path(directory)
        (root / "examples").mkdir()
        shutil.copyfile(CHAMBER, root / "examples" / CHAMBER.name)
        client = Client(args.server.resolve(), root)
        try:
            client.start()
            check_editor(client.call, root)
            check_tree(client.call, args.render)
        finally:
            client.close()
    print("OK")


if __name__ == "__main__":
    main()
