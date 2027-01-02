# Send your first request

Send a request to a local copy of Orbit Books. No API key or live service is needed.

## Open the example
1. [Download the source archive](https://github.com/Calonyction/WingApi/archive/refs/tags/v0.1.4.zip) and unzip it. No build is needed.
2. Open the `examples/orbit-books` folder in WingApi and select **Development**.
3. Enable **Local Mock** under **Extensions**, open it, set port `8787` and select **Start Mock**.

## Send and check

Choose **Books → List books** and select **Send**. Look for `200 OK` on the right and `The Quiet Orbit` as the first title.

![Select a request on the left, edit parameters in the middle and read the response on the right](../../assets/light.png)

Next, send **Check books** under the same operation to see [assertions](tests.md). Stop Local Mock when finished.
