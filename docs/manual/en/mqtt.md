# MQTT

Under **New or import → MQTT**, enter your test broker’s `mqtt://` or `mqtts://` address. Choose 3.1.1 or 5.0 and connect.

## Verify a subscription

1. Subscribe to `books/+` and wait for confirmation.
2. Publish a test message to `books/new` and check incoming messages. Wildcards are for subscriptions only.
3. Disconnect after testing. Set QoS 0, 1 or 2 independently for subscriptions and publications.
