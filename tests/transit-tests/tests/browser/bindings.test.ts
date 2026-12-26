import { beforeAll, describe, expect, test } from "bun:test";

import init, {
  type Everything,
  type PingReplyTs,
  Transit,
  greeting,
  off_ping,
  on_boom,
  on_ping,
  protocol_version,
  route_boom_once,
  route_echo,
  route_echo_everything,
  route_fail,
  route_lookup,
  route_missing,
  route_panic,
  route_ping_once,
  route_sleep,
  route_subscribe,
} from "./pkg/transit_test_proto.js";

const U64_MAX = 2n ** 64n - 1n;
const I64_MIN = -(2n ** 63n);

let transit: Transit;

beforeAll(async () => {
  // A browser would fetch this.
  const wasm = Bun.file(new URL("./pkg/transit_test_proto_bg.wasm", import.meta.url));
  await init({ module_or_path: await wasm.arrayBuffer() });
  transit = await Transit.connect(process.env.SERVER!);
});

/** The value of a reply that should be `Ok`. */
function ok<T>(reply: { Ok: T } | { Err: { report(): string } }): T {
  if ("Err" in reply) throw new Error(reply.Err.report());
  return reply.Ok;
}

/** The error in a reply that should be `Err`. */
function err<E>(reply: { Ok: unknown } | { Err: E }): E {
  if ("Ok" in reply) throw new Error("expected an error");
  return reply.Err;
}

test("constants are functions", () => {
  expect(protocol_version()).toBe(3);
  expect(greeting()).toBe("hello");
});

describe("connecting", () => {
  test("throws when nobody is listening", async () => {
    // Port 1 is reserved, and nothing uses it.
    await expect(Transit.connect("ws://127.0.0.1:1/api")).rejects.toThrow();
  });

  test("throws when the url isn't one", async () => {
    await expect(Transit.connect("not a url")).rejects.toThrow();
  });
});

describe("routes", () => {
  test("answer", async () => {
    expect(ok(await route_echo(transit, "hello"))).toBe("hello");
  });

  test("take messages bigger than one websocket frame", async () => {
    const text = "x".repeat(1024 * 1024);
    expect(ok(await route_echo(transit, text)) === text).toBe(true);
  });

  test("run at the same time", async () => {
    const texts = Array.from({ length: 50 }, (_, i) => `message ${i}`);
    const replies = await Promise.all(texts.map((text) => route_echo(transit, text)));
    expect(replies.map(ok)).toEqual(texts);
  });

  test("send every kind of field there and back", async () => {
    const it: Everything = {
      flag: true,
      unsigned: U64_MAX,
      signed: I64_MIN,
      ratio: 0.1,
      text: "héllo 🚃",
      maybe: "here",
      list: [0, 1, 2 ** 32 - 1],
      shapes: [
        { tag: "dot" },
        { tag: "label", value: "hi" },
        { tag: "circle", value: { radius: 1.5 } },
      ],
    };
    expect(ok(await route_echo_everything(transit, it))).toEqual(it);
  });

  test.each([{}, { maybe: undefined }])("take %p as a missing option", async (maybe) => {
    const it = { flag: false, unsigned: 0n, signed: 0n, ratio: 0, text: "", list: [], shapes: [] };
    const reply = ok(await route_echo_everything(transit, { ...it, ...maybe }));
    expect(reply.maybe).toBeUndefined();
  });

  test("reject a request of the wrong type", async () => {
    // @ts-expect-error
    await expect(route_lookup(transit, "four")).rejects.toThrow();
  });
});

describe("errors", () => {
  test("from the protocol keep their fields", async () => {
    const error = err(await route_lookup(transit, U64_MAX));

    expect(error.inner).toEqual({
      tag: "protocol",
      source: { tag: "not_found", source: { id: U64_MAX } },
    });
    expect(error.display()).toContain(`no user ${U64_MAX}`);
    expect(error.report()).toContain(`no user ${U64_MAX}`);
  });

  test("without fields are just a tag", async () => {
    const { inner } = err(await route_fail(transit));
    expect(inner).toMatchObject({ tag: "protocol", source: { tag: "nope" } });
  });

  test("from a panic are internal", async () => {
    const { inner } = err(await route_panic(transit));
    expect(inner).toMatchObject({ tag: "protocol", source: { tag: "internal_error" } });
  });

  test("from transit itself are told apart", async () => {
    const error = err(await route_missing(transit));

    expect(error.inner.tag).toBe("transit");
    expect(error.display()).not.toBe("");
    expect(error.report()).toContain(error.display());
  });
});

describe("dispatches", () => {
  const answers: [string, (n: number) => PingReplyTs | Promise<PingReplyTs>, string][] = [
    ["a value", (n) => ({ Ok: n }), "answered"],
    ["a promise", async (n) => ({ Ok: n }), "answered"],
    ["an error", () => ({ Err: { tag: "nope", source: undefined } }), "handler_error"],
    [
      "a throw",
      () => {
        throw new Error("on purpose");
      },
      "internal",
    ],
    ["a rejection", () => Promise.reject(new Error("on purpose")), "internal"],
    // @ts-expect-error
    ["the wrong shape", () => "seven", "internal"],
  ];

  test.each(answers)("can be answered with %s", async (_, handler, outcome) => {
    const tx = await on_ping(transit, handler);
    expect(ok(await route_ping_once(transit, tx))).toEqual({ tag: outcome } as any);
  });

  test.each([undefined, null])("with nothing to say are answered with %p", async (nothing) => {
    const tx = await on_boom(transit, () => ({ Ok: nothing as undefined }));
    expect(ok(await route_boom_once(transit, tx))).toEqual({ tag: "answered" });
  });

  test("stop after off_<name>", async () => {
    const tx = await on_ping(transit, (n) => ({ Ok: n }));
    await off_ping(transit, tx);
    expect(ok(await route_ping_once(transit, tx))).toEqual({ tag: "unreachable" });
  });
});

describe("a connection the server closes", () => {
  async function connect() {
    const transit = await Transit.connect(process.env.IMPATIENT_SERVER!);
    const { promise: closed, resolve } = Promise.withResolvers<void>();
    await transit.on_close(resolve);
    return { transit, closed };
  }

  test("calls on_close, and reopens for the next request", async () => {
    const { transit, closed } = await connect();
    ok(await route_echo(transit, "first"));

    await closed;

    expect(ok(await route_echo(transit, "second"))).toBe("second");
  });

  test("keeps the client's dispatch handlers", async () => {
    const { transit, closed } = await connect();
    const tx = await on_ping(transit, (n) => ({ Ok: n }));
    ok(await route_subscribe(transit, tx));

    await closed;

    expect(ok(await route_ping_once(transit, tx))).toEqual({ tag: "answered" });
  });

  test("stays open while a request is running", async () => {
    const { transit } = await connect();
    let closed = false;
    await transit.on_close(() => (closed = true));

    ok(await route_sleep(transit, 400n));

    expect(closed).toBe(false);
  });

  test("survives an on_close handler that throws", async () => {
    const { transit, closed } = await connect();
    await transit.on_close(() => {
      throw new Error("on purpose");
    });
    ok(await route_echo(transit, "first"));

    await closed;

    expect(ok(await route_echo(transit, "second"))).toBe("second");
  });
});
