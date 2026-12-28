package dev.relay.mobile;

import java.nio.charset.StandardCharsets;
import org.json.JSONObject;

final class NativeBridge {
    static { System.loadLibrary("relay_mobile_core"); System.loadLibrary("relay_mobile_jni"); }
    private static native byte[] generate();
    private static native byte[] open(byte[] key, byte[] cert, byte[] directory);
    private static native byte[] call(long handle, byte[] command);
    static native byte[] take(long handle, String sessionId, int kind);
    static native void close(long handle);

    private static byte[] utf8(String value) { return value.getBytes(StandardCharsets.UTF_8); }
    private static JSONObject result(byte[] data) throws Exception {
        if (data == null) throw new IllegalStateException("Relay native operation failed");
        JSONObject response = new JSONObject(new String(data, StandardCharsets.UTF_8));
        if (response.has("error")) throw new IllegalStateException(response.getString("error"));
        return response;
    }
    static JSONObject identity() throws Exception { return result(generate()).getJSONObject("ok"); }
    static long openController(JSONObject identity, String directory) throws Exception {
        return result(open(utf8(identity.getString("keyPem")), utf8(identity.getString("certPem")), utf8(directory)))
            .getJSONObject("ok").getLong("handle");
    }
    static Object command(long handle, JSONObject command) throws Exception {
        return result(call(handle, utf8(command.toString()))).get("ok");
    }
    private NativeBridge() {}
}