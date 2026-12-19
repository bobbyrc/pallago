"""The Legend of Zelda: its own client."""

from hooks import run_client


def start(argv: list[str], rom: str) -> None:
    import Zelda1Client
    from settings import get_settings
    Zelda1Client.DISPLAY_MSGS = get_settings()["tloz_options"]["display_msgs"]  # set in Zelda1Client's __main__ block
    run_client(argv, "ZeldaClient", "Zelda1Client", "ZeldaContext", "nes")
