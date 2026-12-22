"""Generate tiny, deterministic test images for asciify-media tests."""

from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
WIDTH, HEIGHT = 64, 36


def still() -> Image.Image:
    image = Image.new("RGB", (WIDTH, HEIGHT))
    pixels = image.load()
    for y in range(HEIGHT):
        for x in range(WIDTH):
            pixels[x, y] = (
                int(255 * x / (WIDTH - 1)),
                int(255 * y / (HEIGHT - 1)),
                int(128 + 100 * ((x + y) % 7) / 6),
            )
    draw = ImageDraw.Draw(image)
    draw.ellipse((18, 6, 46, 30), fill=(255, 230, 70))
    return image


def animated_gif() -> None:
    frames = []
    for index in range(4):
        image = Image.new("RGB", (32, 24), (12, 24, 48))
        draw = ImageDraw.Draw(image)
        draw.rectangle((4 + index * 5, 4, 14 + index * 5, 18), fill=(240, 180 + index * 15, 40))
        frames.append(image)
    frames[0].save(
        HERE / "animated.gif",
        save_all=True,
        append_images=frames[1:],
        duration=[40, 80, 40, 120],
        loop=0,
        disposal=2,
    )


def main() -> None:
    image = still()
    image.save(HERE / "still.png")
    image.save(HERE / "still.jpg", quality=92)
    image.save(HERE / "still.webp", quality=92)
    animated_gif()
    for path in sorted(HERE.glob("still.*")) + sorted(HERE.glob("animated.gif")):
        print(f"{path.name}: {path.stat().st_size} bytes")


if __name__ == "__main__":
    main()
