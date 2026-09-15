#!/usr/bin/env python3
"""Persistent matcha adapter for hazkey-server's protobuf socket protocol."""

from __future__ import annotations

import argparse
import json
import os
import socket
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import base_pb2


class HazkeyClient:
    def __init__(self, socket_path: Path):
        self.connection = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.connection.connect(str(socket_path))

    def request(self, request: base_pb2.RequestEnvelope) -> base_pb2.ResponseEnvelope:
        payload = request.SerializeToString()
        self.connection.sendall(struct.pack(">I", len(payload)) + payload)
        size = struct.unpack(">I", self._read_exact(4))[0]
        response = base_pb2.ResponseEnvelope()
        response.ParseFromString(self._read_exact(size))
        if response.status != base_pb2.SUCCESS:
            raise RuntimeError(response.error_message or "hazkey request failed")
        return response

    def close(self) -> None:
        self.connection.close()

    def _read_exact(self, size: int) -> bytes:
        chunks: list[bytes] = []
        remaining = size
        while remaining:
            chunk = self.connection.recv(remaining)
            if not chunk:
                raise RuntimeError("hazkey-server closed the socket")
            chunks.append(chunk)
            remaining -= len(chunk)
        return b"".join(chunks)


def empty_request(field: str) -> base_pb2.RequestEnvelope:
    request = base_pb2.RequestEnvelope()
    getattr(request, field).SetInParent()
    return request


def configure_profile(
    client: HazkeyClient,
    candidate_limit: int,
    zenzai: bool,
    use_context: bool,
) -> None:
    response = client.request(empty_request("get_config"))
    if not response.current_config.profiles:
        raise RuntimeError("hazkey-server returned no default profile")
    profile = response.current_config.profiles[0]
    profile.use_default_history_settings = False
    profile.use_profile_independent_history = False
    profile.use_input_history = False
    profile.stop_store_new_history = True
    profile.use_default_zenzai_settings = False
    profile.zenzai_enable = zenzai
    profile.zenzai_contextual_mode = zenzai and use_context
    profile.zenzai_backend_device_name = "CPU"
    profile.zenzai_infer_limit = 10
    profile.num_candidates_per_page = candidate_limit

    request = base_pb2.RequestEnvelope()
    request.set_config.profiles.add().CopyFrom(profile)
    client.request(request)

    if zenzai:
        effective = client.request(empty_request("get_config")).current_config
        device_names = {device.name for device in effective.available_zenzai_backend_devices}
        if not effective.zenzai_model_available:
            raise RuntimeError("Zenzai model is unavailable; refusing classical fallback")
        if "CPU" not in device_names:
            raise RuntimeError("Zenzai CPU backend is unavailable; refusing classical fallback")


def convert(
    client: HazkeyClient,
    reading: str,
    context: str,
    candidate_limit: int,
) -> tuple[list[dict[str, object]], bool]:
    client.request(empty_request("new_composing_text"))
    context_request = base_pb2.RequestEnvelope()
    context_request.set_context.context = context
    context_request.set_context.anchor = len(context)
    client.request(context_request)

    for character in reading:
        input_request = base_pb2.RequestEnvelope()
        input_request.input_char.text = character
        client.request(input_request)

    candidates_request = base_pb2.RequestEnvelope()
    candidates_request.get_candidates.is_suggest = False
    started = time.monotonic_ns()
    response = client.request(candidates_request)
    engine_duration_ns = time.monotonic_ns() - started
    full_text = [
        candidate
        for candidate in response.candidates.candidates
        if not candidate.sub_hiragana
    ]
    candidates = [
        {
            "text": candidate.text,
            "unit": "full-text",
            "score": None,
            "boundaries": None,
            "source": "hazkey-main-result",
        }
        for candidate in full_text[:candidate_limit]
    ]
    return candidates, len(full_text) > candidate_limit, engine_duration_ns


def wait_for_socket(socket_path: Path, server: subprocess.Popen[bytes]) -> None:
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if server.poll() is not None:
            raise RuntimeError(f"hazkey-server exited with status {server.returncode}")
        if socket_path.exists():
            return
        time.sleep(0.01)
    raise RuntimeError("hazkey-server socket did not become ready")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--server", type=Path, required=True)
    parser.add_argument("--dictionary", type=Path, required=True)
    parser.add_argument("--build-id", required=True)
    parser.add_argument("--server-candidate-limit", type=int, default=10)
    parser.add_argument("--zenzai", action="store_true")
    parser.add_argument("--use-context", action="store_true")
    parser.add_argument("--model", type=Path)
    arguments = parser.parse_args()
    if not arguments.dictionary.is_dir():
        parser.error(f"dictionary does not exist: {arguments.dictionary}")
    if arguments.zenzai and (arguments.model is None or not arguments.model.is_file()):
        parser.error("--zenzai requires an existing --model file")

    with tempfile.TemporaryDirectory(prefix="matcha-hazkey-") as temporary:
        root = Path(temporary)
        directories = {
            name: root / name for name in ("runtime", "config", "data", "state", "cache")
        }
        for directory in directories.values():
            directory.mkdir()
        environment = os.environ.copy()
        for name, directory in directories.items():
            environment[f"XDG_{name.upper()}_HOME" if name != "runtime" else "XDG_RUNTIME_DIR"] = str(directory)
        environment["HAZKEY_DICTIONARY"] = str(arguments.dictionary)
        if arguments.zenzai:
            environment["HAZKEY_ZENZAI_MODEL"] = str(arguments.model)
            environment["GGML_BACKEND_DIR"] = "/opt/hazkey/libllama"
            environment["LD_LIBRARY_PATH"] = "/opt/hazkey/libllama"
        server = subprocess.Popen(
            [str(arguments.server)],
            env=environment,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        socket_path = directories["runtime"] / f"hazkey-server.{os.getuid()}.sock"
        client = None
        try:
            wait_for_socket(socket_path, server)
            client = HazkeyClient(socket_path)
            configure_profile(
                client,
                arguments.server_candidate_limit,
                arguments.zenzai,
                arguments.use_context,
            )
            descriptor = {
                "engine_id": "hazkey",
                "build_id": arguments.build_id,
                "capabilities": {
                    "full_text_n_best": True,
                    "segment_candidates": False,
                    "boundaries": False,
                    "left_context": arguments.use_context,
                    "learning": False,
                    "prediction": False,
                    "scores": False,
                },
                "score_order": "unspecified",
                "score_stage": "final-ranking",
            }
            print(json.dumps(descriptor, ensure_ascii=False), flush=True)
            for line in sys.stdin:
                request = json.loads(line)
                try:
                    candidates, truncated, engine_duration_ns = convert(
                        client,
                        request["reading"],
                        (request.get("left_context") or "") if arguments.use_context else "",
                        request["candidate_limit"],
                    )
                    response = {
                        "case_id": request["case_id"],
                        "request_id": request["request_id"],
                        "status": "success",
                        "candidates": candidates,
                        "truncated": truncated,
                        "error": None,
                        "duration_ns": None,
                        "engine_duration_ns": engine_duration_ns,
                    }
                except Exception as error:
                    response = {
                        "case_id": request.get("case_id", ""),
                        "request_id": request.get("request_id", ""),
                        "status": "error",
                        "candidates": [],
                        "truncated": True,
                        "error": str(error),
                        "duration_ns": None,
                        "engine_duration_ns": None,
                    }
                print(json.dumps(response, ensure_ascii=False), flush=True)
        finally:
            if client is not None:
                client.close()
            server.terminate()
            try:
                server.wait(timeout=5)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
