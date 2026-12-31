# Rust

- Check lengths, offsets and their sums for overflow and bounds before slicing or allocating. Try a truncated input and an oversized length.
- For streaming input, split a valid sample at the field you changed. Check that the reader can resume when the rest arrives.
- At an `unsafe` boundary, trace who owns each pointer and how long it stays valid. Explain why the call is safe, including on failure.
