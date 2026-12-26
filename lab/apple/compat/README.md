# Apple compatibility fixtures

The [iOS client](ios/), [public declarations](public-api.txt) and [Mac client](macos/) are fixed inputs for SDK compatibility checks. The [iOS](../ios-compatibility/check.sh) and [macOS](../mac-client.sh) scripts build the clients against the current Swift package in a temporary directory.

Keep the fixtures unchanged when editing the [players](../../../apps/). Add a separate baseline when testing a new API version.
