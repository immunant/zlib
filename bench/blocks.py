"""Compare the private DEFLATE block encoders with identical token streams."""

import random
import struct

from tables import compare


def samples():
    rng = random.Random(1)

    def sample(tokens, flags):
        return struct.pack("<II", len(tokens), flags) + b"".join(
            struct.pack("<HBB", d, lc, 0) for d, lc in tokens
        )

    a, b = 1, 2
    skewed = []
    for i in range(18):
        skewed.extend([(0, i)] * a)
        a, b = b, a + b
    yield sample(skewed, 1)
    for i in range(512):
        n = rng.choice([0, 1, 17, 126, 257, 1024, 4095, 8191, 16383])
        flags = i % 16
        if i % 5 == 0:
            flags |= 16
        if i % 13 == 0:
            flags |= 48
        alphabet = rng.choice([1, 2, 10, 100, 256])
        prob = 0 if flags & 16 else rng.random()
        yield sample(
            [
                (
                    (rng.randint(1, 32506), rng.randrange(256))
                    if rng.random() < prob
                    else (0, rng.randrange(alphabet))
                )
                for _ in range(n)
            ],
            flags,
        )


if __name__ == "__main__":
    compare("blocks", "trees.o", samples())
