"""Makes the two short signals of the recorder. Usage: sounds.py <folder>"""
import math
import struct
import sys
import wave

RATE = 48_000


def note(hz, start, length, level):
    def at(t):
        t -= start
        if not 0 <= t < length:
            return 0.0
        fade = min(1.0, t / 0.006) * math.exp(-5 * t / length) * min(1.0, (length - t) / 0.02)
        tone = math.sin(math.tau * hz * t) + 0.25 * math.sin(math.tau * 2 * hz * t)
        return level * fade * tone

    return at


def save(path, notes, length):
    samples = [sum(n(i / RATE) for n in notes) for i in range(int(RATE * length))]
    with wave.open(path, "wb") as f:
        f.setnchannels(1)
        f.setsampwidth(2)
        f.setframerate(RATE)
        f.writeframes(b"".join(struct.pack("<h", round(32767 * max(-1, min(1, s)))) for s in samples))


folder = sys.argv[1]
# Up: saved. Down and lower: not saved.
save(f"{folder}/saved.wav", [note(880, 0, 0.16, 0.5), note(1318.5, 0.09, 0.22, 0.5)], 0.32)
save(f"{folder}/failed.wav", [note(392, 0, 0.18, 0.6), note(261.6, 0.15, 0.28, 0.6)], 0.44)
