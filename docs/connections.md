# Connections

What a connection does from start to finish, and what happens when something goes wrong.

## One connection, lots of requests

A client keeps one connection open and puts every request on it. Requests are independent: each gets a random id, responses come back in whatever order they finish, and a slow request doesn't hold up a fast one.

Dispatches ([server → client](dispatch.md)) use the same connection, going the other way.

## Limits

| Limit              | Side                   | Default | Past it                                                                                                         |
| ------------------ | ---------------------- | ------- | --------------------------------------------------------------------------------------------------------------- |
| `max_in_flight`    | client                 | 64      | New requests wait for a free slot.                                                                              |
| `max_in_flight`    | server, per connection | 64      | New requests get an internal error ("too many requests in flight") straight away.                               |
| `max_connections`  | server                 | 512     | New connections wait in the OS backlog until one closes.                                                        |
| `max_frame_len`    | server                 | 5 MiB   | A bigger request **closes the connection**. A bigger response becomes an internal error ("response too large"). |
| `max_response_len` | client                 | 5 MiB   | A bigger response **closes the connection**.                                                                    |

Keep the client's `max_in_flight` at or under the server's, and its `max_response_len` at or over the server's `max_frame_len`. With the defaults, both sides already match.

The client's `max_in_flight` also caps the dispatches it handles at once, and past that they get the same internal error.

An over-long frame closes the connection because nothing after it can be trusted: transit can't skip a frame it refuses to read. Every other request on that connection fails with "connection closed". If your requests can get big, raise `max_frame_len`, or split them up.

## Timeouts

| What                                           | How long                       | Where                               |
| ---------------------------------------------- | ------------------------------ | ----------------------------------- |
| A `route` call                                 | 60s (`ClientOptions::timeout`) | client                              |
| Reading one frame, once its length has arrived | 30s                            | both                                |
| Writing one frame                              | 30s                            | both                                |
| TLS and websocket handshakes                   | 10s                            | server                              |
| A dispatch                                     | none                           | server, see [dispatch](dispatch.md) |

A timed-out `route` call fails on its own, and the connection stays up. A frame read or write that times out closes the connection.

## Idle connections and goaway

The server closes connections nobody is using:

1. Nothing has arrived for `idle_timeout` (60s), and no request or dispatch is in flight.
2. The server sends a **goaway**.
3. If the client has nothing in flight, it closes the connection. Its next request reconnects.
4. The server keeps reading for `goaway_grace` (5s), in case a request was already on its way. Anything that arrives in that time still gets handled, and the wait starts over.
5. Then it waits for running requests to finish, flushes their responses, and hangs up.

So an idle close never drops a request. The only cost is a reconnect on the next one.

Clients don't send goaways. Their connections stay open until the server, the network, or `drop` ends them.

## Reconnecting

The client reconnects lazily: when a connection has died, the next `route` call opens a new one before sending. Requests that were in flight when it died fail with "connection closed", and nothing gets retried for you.

Dispatch handlers registered on the client survive a reconnect. But the server only knows about a `NotifyTx` from requests on the connection it came in on, so after reconnecting, send it again. The client's `on_close` runs a callback every time a connection closes, which is the place to do that.

## When things break

| What happened                                     | What the caller sees                      | The connection                         |
| ------------------------------------------------- | ----------------------------------------- | -------------------------------------- |
| Your handler returned an error                    | your error                                | stays up                               |
| Your handler panicked                             | `InternalError`                           | stays up                               |
| A client's dispatch handler panicked or threw     | `InternalError`, on the server            | stays up                               |
| Request didn't decode                             | `InternalError`                           | stays up                               |
| Server has no such route, or the types differ     | "unknown route"                           | stays up                               |
| Client and server disagree on `unstable`          | "stability mismatch"                      | stays up                               |
| Request bigger than `max_frame_len`               | "connection closed", for everything on it | closes                                 |
| Garbage on the wire (a frame too short to be one) | "connection closed"                       | closes                                 |
| Network died                                      | "connection closed"                       | closes, reconnects on the next request |
| No response within `timeout`                      | "timed out"                               | stays up                               |

A response that arrives after its request timed out is dropped quietly.
