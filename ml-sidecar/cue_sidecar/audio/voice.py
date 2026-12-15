"""voice_start / voice_stop: push-to-talk. The mic is open only between the two requests; the audio is buffered from the
first instant (the speech model may still be loading on the first use) and turned into one piece of text on stop."""
import asyncio
import queue
import threading
from collections.abc import Callable
from typing import Any

import numpy as np

from . import handlers as h
from .capture import AudioError, DeviceSource, WavSource

FEED_TICK_S = 0.06
FINISH_TIMEOUT_S = 30  # how long `voice_stop` waits for the engine (first use includes loading the model)


class Voice:
    def __init__(self, get_engine, source, on_error: Callable[[str], None] = lambda message: None):
        self._get_engine, self._source, self._on_error = get_engine, source, on_error
        self._q: queue.Queue[np.ndarray] = queue.Queue()
        self._lines: dict[int, str] = {}  # line id -> newest text; dict order = order of first appearance
        self._ended = threading.Event()
        self._error: str | None = None
        self._thread = threading.Thread(target=self._work, name="voice", daemon=True)

    def start(self) -> None:
        self._source.start(self._q.put)  # raises AudioError if the mic cannot be opened
        self._thread.start()

    def _drain(self) -> list[np.ndarray]:
        out = []
        try:
            while True:
                out.append(self._q.get_nowait())
        except queue.Empty:
            pass
        return out

    def _work(self) -> None:
        stream = None
        try:
            engine = self._get_engine()  # first use loads the model; audio keeps buffering meanwhile
            stream = engine.open_stream(lambda i, tx, fin: self._lines.__setitem__(i, tx))
            while True:
                ended = self._ended.is_set()  # read before draining: audio queued before the end is still fed
                chunks = self._drain()
                if chunks:
                    stream.add_audio(np.concatenate(chunks))
                if ended:
                    break
                self._ended.wait(FEED_TICK_S)
        except Exception as e:
            self._error = str(e) if isinstance(e, AudioError) else f"Speech engine failed: {e}"
            # Nothing can be answered now: close the microphone at once and tell the app, instead of listening on until
            # the keys are let go. `finish` still raises the same error then.
            self._source.stop()
            self._on_error(self._error)
        finally:
            if stream is not None:
                try:
                    stream.close()  # flushes the last line
                except Exception:
                    pass

    def finish(self) -> str:
        """Close the mic, let the engine finish what was heard and return it as one text."""
        self._source.stop()
        self._ended.set()
        self._thread.join(timeout=FINISH_TIMEOUT_S)
        if self._thread.is_alive():  # first use can load the model for a long time; never answer "nothing heard" then
            raise AudioError("The speech model is still loading. Try again in a moment.")
        if self._error:
            raise AudioError(self._error)
        return " ".join(t.strip() for t in self._lines.values() if t.strip())

    def abort(self) -> None:
        self._source.stop()
        self._ended.set()
        self._thread.join(timeout=5)


def _drop(session) -> None:
    v: Voice | None = session.state.pop("voice", None)
    if v is not None:
        v.abort()


def _close_engine(session) -> None:
    _drop(session)
    e = session.state.pop("voice_engine", None)
    if e is not None:
        e.close()


def _engine_getter(session):
    def get():
        eng = session.state.get("voice_engine")
        if eng is None:
            eng = session.state["voice_engine"] = h.ENGINE_FACTORY()
        return eng

    return get


async def voice_start(session, payload: dict[str, Any]) -> dict[str, Any]:
    loop = asyncio.get_running_loop()
    await loop.run_in_executor(None, _drop, session)
    if payload.get("file") and h.DEBUG_FILES:
        source = WavSource(str(payload["file"]), realtime=bool(payload.get("realtime", True)))
    else:
        source = DeviceSource("mic")
    v = Voice(_engine_getter(session), source,
              on_error=lambda message: session.emit("voice_status", {"state": "error", "message": message}))
    try:
        await loop.run_in_executor(None, v.start)
    except AudioError as e:
        raise RuntimeError(str(e)) from e
    session.state["voice"] = v
    if not session.state.get("voice_hooked"):
        session.state["voice_hooked"] = True
        session.on_close.append(lambda: _close_engine(session))
    return {"state": "listening"}


async def voice_stop(session, payload: dict[str, Any]) -> dict[str, Any]:
    v: Voice | None = session.state.pop("voice", None)
    if v is None:
        return {"text": ""}
    try:
        text = await asyncio.get_running_loop().run_in_executor(None, v.finish)
    except AudioError as e:
        raise RuntimeError(str(e)) from e
    return {"text": text}


HANDLERS = {"voice_start": voice_start, "voice_stop": voice_stop}
