# Server-sent events

Select GET or POST under **New or import → SSE** and enter the stream URL. WingApi adds `Accept: text/event-stream` automatically.

## Connect and inspect

Use string pairs for headers and query parameters, for example `{"topic":"books"}`. Connect to see events as they arrive and disconnect when finished. Regular HTTP requests can also recognize SSE responses.

## No events arriving?

Check the response `Content-Type`, subscription parameters and whether the server published an event. If all events arrive together, check for proxy buffering.
