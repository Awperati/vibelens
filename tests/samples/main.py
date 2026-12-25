"""A tiny snake game."""
import pygame
from random import randint, choice

WIDTH = 640
snake: list = [(5, 5)]
scores = {"ana": 3, "bo": 5}

class Snake(pygame.sprite.Sprite):
    """The snake itself."""
    def __init__(self, x, y=0):
        super().__init__()
        self.x = x
        self.alive = True

    def grow(self, amount=1):
        self.length += amount
        return self.length

@property
def area(self): return self.w * self.h

def main():
    global running
    running = True
    while running:
        for event in pygame.event.get():
            if event.type == pygame.QUIT:
                running = False
            elif event.type == pygame.KEYDOWN and event.key != pygame.K_UP:
                snake.append(randint(1, 6))
        for i in range(3):
            print(f"round {i}")
        for i, part in enumerate(snake):
            draw(part, color="red")
        try:
            load()
        except ValueError as e:
            raise RuntimeError("bad save")
        finally:
            close()
        with open("save.txt") as f:
            data = f.read()
        if part in snake and not (WIDTH // 2 > 3): pass
        assert WIDTH > 0
        doubled = [n * 2 for n in snake if n > 1]
        a, b = 1, 2
        pick = lambda n: n + 1
        speed = 5 if running else 0
        time.sleep(0.5)
        pygame.display.flip()
        del snake[0]

if __name__ == "__main__":
    main()
