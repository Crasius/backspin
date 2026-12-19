# Counter series for the quiet-line tests

Each file is one recording of the byte counters of the network interface that routes to the
internet, read once a second by `bsp_cloud::LineCounters` on a PC with a 2.5 Gbit/s Ethernet
adapter. A line holds the milliseconds since the first sample, the interface's `InOctets` and
`OutOctets`, and the bytes of our own upload since the sample before. The tests in
`src/gate/line_tests.rs` and `src/measure/measure_tests.rs` read them.

| File | What ran |
|---|---|
| `quiet.txt` | Nothing of the test. The PC's background traffic stays under 2 Mbit/s and bursts to 1.0 to 1.5 Mbit/s every few seconds. |
| `busy.txt` | A download of about 25 Mbit/s in every interval. |
| `upload.txt` | An upload of ours at 20 Mbit/s in every interval, with the bytes it handed to its socket. |

The series of a wrapping counter and of a changed interface are made from these in the tests.

## How they were recorded

The counters, from the crate's folder:

```
BSP_LINE_OUT=<file> BSP_LINE_SECONDS=<n> cargo test -p bsp-cloud --lib -- --ignored record_a_counter_series
```

It writes `ms wall-clock-ms received sent`. Beside it ran:

- `busy.txt`: `curl -s -o /dev/null --limit-rate 3M "https://speed.cloudflare.com/__down?bytes=99000000"`.
  The lines before and after the download are cut off.
- `upload.txt`: a script that posted 125 MB of zeros to `https://speed.cloudflare.com/__up` at
  2.5 MB/s and logged the wall clock and the bytes handed to the socket every 50 ms. The `own`
  column is that log read at each sample's wall clock. The lines before and after the upload
  are cut off.

## What the upload recording shows

Over its 51 s the interface sent 127,466,881 bytes for 125,000,000 of ours (2.0 % more) and
received 2,224,905 (1.8 % of ours). In single seconds the sent bytes ran up to 9.6 % ahead of
the bytes the uploader had counted by then, and fell as far behind in the next. With a
sixteenth of our bytes taken off each direction (`OWN_OVERHEAD`), the apparent other traffic
stayed under 0.67 Mbit/s sent and 0.26 Mbit/s received in every second.
