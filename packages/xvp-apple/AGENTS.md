# Apple SDK

- Check which actor owns each value. After an `await`, verify the result still belongs to the current source before updating player state.
- Try replacing a source with work in flight. Check that old tasks and observers stop and that late callbacks cannot use a released bridge handle.
