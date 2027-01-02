# gRPC

Choose gRPC under **New or import** and enter the service address.

## Call a method

1. Discover methods through server reflection or load the matching Proto definition.
2. Select the service and method, fill in the request according to the message definition and add required metadata.
3. Invoke the method. Check gRPC status and response messages. For `UNIMPLEMENTED`, verify the service name, method and schema version.

## Streaming

Server streams return multiple messages. For client streaming, finish sending after the last input. Bidirectional streams allow alternating sends and receives.
