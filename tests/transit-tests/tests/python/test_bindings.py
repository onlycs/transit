import asyncio
import os

import pytest
import pytest_asyncio

from bindings import transit, transit_core
from bindings import transit_test_proto as proto

U64_MAX = 2**64 - 1
I64_MIN = -(2**63)


def options(port, tls=None):
    return transit.ConnectOptions(address="127.0.0.1", port=int(port), tls=tls)


def tls_options(ca):
    return options(
        os.environ["TLS_PORT"],
        transit.TlsOptions(
            server_name="localhost", ca=transit.RootCa.PEM(ca), client=None
        ),
    )


@pytest_asyncio.fixture(scope="session", autouse=True)
async def event_loop_for_handlers():
    proto.uniffi_set_event_loop(asyncio.get_running_loop())


@pytest_asyncio.fixture
async def client():
    return await transit.connect(options(os.environ["PORT"]))


@pytest_asyncio.fixture
async def impatient():
    """A client of a server that closes idle connections almost immediately."""
    return await transit.connect(options(os.environ["IMPATIENT_PORT"]))


class Ping(proto.PingHandler):
    """Answers with whatever `answer` returns or raises."""

    def __init__(self, answer):
        self.answer = answer

    async def handle(self, request):
        await asyncio.sleep(0)
        return self.answer(request)


class Closed(transit.CloseHandler):
    """Sets an event when the connection closes."""

    def __init__(self):
        self.loop = asyncio.get_running_loop()
        self.event = asyncio.Event()

    def closed(self):
        self.loop.call_soon_threadsafe(self.event.set)


def raises(error):
    def answer(_):
        raise error

    return answer


def test_constants_are_functions():
    assert proto.protocol_version() == 3
    assert proto.greeting() == "hello"


async def test_connecting_fails_when_nobody_is_listening():
    # Port 1 is reserved, and nothing uses it.
    with pytest.raises(transit.ConnectError.Inner):
        await transit.connect(options(1))


async def test_connecting_fails_with_a_bad_ca():
    with pytest.raises(transit.ConnectError.Inner):
        await transit.connect(tls_options(b"not a pem"))


async def test_a_connect_error_has_display_and_report():
    with pytest.raises(transit.ConnectError.Inner) as raised:
        await transit.connect(options(1))
    assert raised.value.display() in raised.value.report()


async def test_connecting_over_tls():
    with open(os.environ["TLS_CA"], "rb") as ca:
        client = await transit.connect(tls_options(ca.read()))
    assert await proto.route_echo(client, "hello") == "hello"


async def test_a_route_answers(client):
    assert await proto.route_echo(client, "hello") == "hello"


async def test_a_route_takes_big_messages(client):
    text = "x" * 1024 * 1024
    same = await proto.route_echo(client, text) == text
    assert same


async def test_routes_run_at_the_same_time(client):
    texts = [f"message {i}" for i in range(50)]
    replies = await asyncio.gather(*(proto.route_echo(client, text) for text in texts))
    assert replies == texts


@pytest.mark.parametrize("maybe", ["here", None])
async def test_every_kind_of_field_goes_there_and_back(client, maybe):
    it = proto.Everything(
        flag=True,
        unsigned=U64_MAX,
        signed=I64_MIN,
        ratio=0.1,
        text="héllo 🚃",
        maybe=maybe,
        list=[0, 1, 2**32 - 1],
        shapes=[
            proto.Shape.DOT(),
            proto.Shape.LABEL("hi"),
            proto.Shape.CIRCLE(radius=1.5),
        ],
    )
    assert await proto.route_echo_everything(client, it) == it


async def test_a_protocol_error_keeps_its_fields(client):
    with pytest.raises(proto.LookupFfiError.Protocol) as raised:
        await proto.route_lookup(client, U64_MAX)

    error = raised.value
    assert isinstance(error.source, proto.LookupError.NotFound)
    assert error.source.source.id == U64_MAX
    assert f"no user {U64_MAX}" in error.display()
    assert f"no user {U64_MAX}" in error.report()


async def test_a_panic_is_an_internal_error(client):
    with pytest.raises(proto.PanicFfiError.Protocol) as raised:
        await proto.route_panic(client)
    assert isinstance(raised.value.source, proto.TestError.InternalError)


async def test_transits_own_errors_are_told_apart(client):
    with pytest.raises(proto.MissingFfiError.Transit) as raised:
        await proto.route_missing(client)
    assert raised.value.display() in raised.value.report()


INTERNAL = transit_core.InternalError(message="on purpose")


@pytest.mark.parametrize(
    "answer, outcome",
    [
        pytest.param(lambda n: n, proto.Outcome.ANSWERED, id="a value"),
        pytest.param(
            raises(proto.TestError.Nope(proto.Nope())),
            proto.Outcome.HANDLER_ERROR,
            id="its own error",
        ),
        pytest.param(
            raises(proto.TestError.InternalError(INTERNAL)),
            proto.Outcome.INTERNAL,
            id="an internal error",
        ),
        pytest.param(
            raises(ValueError("on purpose")),
            proto.Outcome.INTERNAL,
            id="any other exception",
        ),
    ],
)
async def test_a_dispatch_can_be_answered_with(client, answer, outcome):
    tx = await proto.on_ping(client, Ping(answer))
    assert await proto.route_ping_once(client, tx) == outcome


async def test_a_dispatch_stops_after_off(client):
    tx = await proto.on_ping(client, Ping(lambda n: n))
    await proto.off_ping(client, tx)
    assert await proto.route_ping_once(client, tx) == proto.Outcome.UNREACHABLE


async def test_a_closed_connection_calls_on_close_and_reopens(impatient):
    closed = Closed()
    await impatient.on_close(closed)
    await proto.route_echo(impatient, "first")

    await closed.event.wait()

    assert await proto.route_echo(impatient, "second") == "second"


async def test_a_raising_close_handler_doesnt_break_the_client(impatient):
    class Raises(transit.CloseHandler):
        def closed(self):
            raise ValueError("on purpose")

    # One on each side, so it's between two that work.
    before, after = Closed(), Closed()
    for handler in (before, Raises(), after):
        await impatient.on_close(handler)

    # Twice, to know the handlers are still there after the first time.
    for _ in range(2):
        await proto.route_echo(impatient, "hello")
        async with asyncio.timeout(5):
            await before.event.wait()
            await after.event.wait()
        before.event.clear()
        after.event.clear()


async def test_dispatch_handlers_outlive_the_connection(impatient):
    closed = Closed()
    await impatient.on_close(closed)
    tx = await proto.on_ping(impatient, Ping(lambda n: n))
    await proto.route_subscribe(impatient, tx)

    await closed.event.wait()

    assert await proto.route_ping_once(impatient, tx) == proto.Outcome.ANSWERED
