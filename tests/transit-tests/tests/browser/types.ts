// What the generated types should and shouldn't allow. Only type-checked,
// never run.

import {
  type Everything,
  type LookupError,
  type Transit,
  on_boom,
  on_ping,
  route_echo_everything,
  route_fail,
  route_lookup,
} from "./pkg/transit_test_proto.js";

declare const transit: Transit;

export async function routes() {
  await route_lookup(transit, 4n);
  // @ts-expect-error 64-bit integers are bigints
  await route_lookup(transit, 4);
  // @ts-expect-error it takes a request
  await route_lookup(transit);
  await route_fail(transit);
}

export async function errors() {
  const reply = await route_lookup(transit, 4n);
  if ("Ok" in reply) return;

  const error = reply.Err.inner;
  if (error.tag === "transit") {
    const report: string = error.source.report;
    return report;
  }

  const source: LookupError = error.source;
  if (source.tag === "not_found") {
    const id: bigint = source.source.id;
    return id;
  }
  const message: string = source.source.message;
  return message;
}

export async function records() {
  const it: Everything = {
    flag: true,
    unsigned: 1n,
    signed: -1n,
    ratio: 0.5,
    text: "text",
    // `maybe` is optional
    list: [1, 2],
    shapes: [{ tag: "dot" }, { tag: "label", value: "hi" }, { tag: "circle", value: { radius: 1 } }],
  };
  await route_echo_everything(transit, it);

  // @ts-expect-error not a shape
  it.shapes.push({ tag: "square" });
}

export async function handlers() {
  await on_ping(transit, (n) => ({ Ok: n }));
  await on_ping(transit, async (n) => ({ Ok: n }));
  // @ts-expect-error the wrong type of reply
  await on_ping(transit, () => ({ Ok: "text" }));

  await on_boom(transit, () => ({ Ok: undefined }));
}

export async function a_handler_can_reply_with_an_internal_error() {
  await on_ping(transit, () => ({
    Err: { tag: "internal_error", source: { message: "broken" } },
  }));
}
