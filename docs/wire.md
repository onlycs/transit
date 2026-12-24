# The wire format

You don't need any of this to use transit. It's here for people who want to know what's going over the wire, or who want to write another implementation.

Everything is little-endian.

## Names

- A **wire frame** (abbr. `wframe`) is what goes over the transport: `{length}{frame}`.
- A **frame** is one message:
  - a request: `{message id}{route id}{dframe}`
  - a response: `{message id}{dframe}`
- A **data frame** (abbr. `dframe`) is the data itself, [bitcode](https://github.com/SoftbearStudios/bitcode)-encoded.

```text
request wframe                                       response wframe
┌──────────┬────────────┬──────────┬────────┐        ┌──────────┬────────────┬────────┐
│ length   │ message id │ route id │ dframe │        │ length   │ message id │ dframe │
│ u32      │ u64        │ u64      │ ...    │        │ u32      │ u64        │ ...    │
└──────────┴────────────┴──────────┴────────┘        └──────────┴────────────┴────────┘
  4 bytes     8 bytes     8 bytes                      4 bytes     8 bytes
```

That's 20 bytes of overhead per request and 12 per response.

- `length` is the length of the frame: everything after the length itself.
- A request's dframe is the bitcode-encoded request.
- A response's dframe is the bitcode-encoded `Result<T, E>`, or nothing (see below).

## The message id

```text
bit    0      1      2       3        4..7           8..63
    ┌──────┬──────┬───────┬───────┬──────────┬────────────────────┐
    │ uns. │ dir. │ meta  │ meta  │ reserved │ tail (random, u56) │
    └──────┴──────┴───────┴───────┴──────────┴────────────────────┘
```

- **bit 0, unstable:** set if the sender hashed its route ids with the `unstable` feature. See [stability](stability.md).
- **bit 1, direction:** 0 for a request, 1 for a response.
- **bits 2–3, meta:** what these mean depends on the direction.
  - request: bit 2 is **dispatch**: 1 if the server sent it to the client, 0 if the client sent it to the server.
  - response: bit 2 is **goaway**, bit 3 is **unknown**.
- **bits 4–7:** reserved, i.e. probably zero but we don't check.
- **bits 8–63, tail:** random. It's the request's identity: a response has the same tail as its request, and that's how they get matched up.

## The route id

The u64 after a request's message id says what to run.

- **Client → server:** the [route id](stability.md#route-ids), the hash of the route's name and types.
- **Server → client** (dispatch bit set): the id inside the `NotifyTx` the client handed out.

A peer only accepts requests going its way: a server ignores requests with the dispatch bit set, and a client ignores ones without it.

## Responses

The responder copies the request's message id, flips the direction to response, and sets the meta:

| Case                                             | Meta                                                    | dframe                     |
| ------------------------------------------------ | ------------------------------------------------------- | -------------------------- |
| Normal answer                                    | none                                                    | the encoded `Result<T, E>` |
| No such route (or handler)                       | unknown                                                 | empty                      |
| The `unstable` bit doesn't match the responder's | none, but the responder writes **its own** unstable bit | empty                      |

The requester checks the unstable bit on every response. If it doesn't match its own, the request fails with "stability mismatch".

## Goaway

When the server wants to close an idle connection, it sends a response with the goaway bit set, a zero tail, and no data. It doesn't answer any request. A client with nothing in flight closes the connection when it sees one. See [connections](connections.md#idle-connections-and-goaway).

## Limits

- `length` can't be more than the receiver's maximum (`max_frame_len` on the server, `max_response_len` on the client). A bigger one closes the connection, without reading it.
- A frame shorter than a message id (8 bytes), or a request shorter than a message id plus a route id (16 bytes), closes the connection.
- Once its length has arrived, the rest of a frame has 30 seconds to show up.
