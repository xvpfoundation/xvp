# Web SDK

- Check the path a browser takes when the API or codec you use is missing. Test the fallback as well.
- Check who owns a buffer after a worker transfer. Reacquire views of WebAssembly memory after calls that can grow it.
- Trace a seek or a close while decoding. Release discarded frames and WebAssembly objects even when work is cancelled.
