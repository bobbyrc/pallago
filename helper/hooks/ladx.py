"""Links Awakening DX: its own client."""


EXTRA_ARGS = ["--no-magpie"]  # Magpie listens on every interface; pallago keeps listeners on 127.0.0.1


def start(argv: list[str], rom: str) -> None:
    from worlds.ladx.LinksAwakeningClient import launch
    launch(*argv)
