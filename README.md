# transit

The first binary communication protocol with almost no overhead[^1].

## Project goals

- [x] The client and server already agree on the protocol
- [x] Very little overhead
- [x] FFI or similar for other languages
- [x] Transport and async-runtime agnostic
- [x] Can work on the web
- [x] The best DX I can come up with for this sort of thing
- [ ] `no_std` (this will happen eventually)

## Documentation

[the docs](docs/README.md)

## AI Usage

I am using Claude to write the proc-macros and the documentation. I read through the documentation to make sure they are clear enough. Everything else is either hand-written by a real human (me! probably) or such a tiny QoL improvement that the OG GitHub Copilot (yes, the autocomplete thing) could have done it.

[^1]: Transit has only 20 bytes of overhead for requests and 12 bytes for responses. Everything else is _your data_. Pretty crazy.
