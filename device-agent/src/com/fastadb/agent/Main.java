/**
 * [INPUT]: depends on Protocol, UiAutomatorBridge, InputController, ScreenCapture, UiTreeDumper, android.net.LocalServerSocket, android.net.LocalSocket
 * [OUTPUT]: provides Main.main entrypoint for `app_process / com.fastadb.agent.Main` serving persistent JSON-RPC commands
 * [POS]: process root and request router within device-agent; launched by fast-adb-core/src/warm_agent.rs
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
package com.fastadb.agent;

import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.os.Build;
import android.os.Looper;
import android.os.Process;
import android.os.SystemClock;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.atomic.AtomicBoolean;

public final class Main {
    private static final String DEFAULT_SOCKET = "fast-adb-agent";

    private final String version;
    private final UiAutomatorBridge bridge;
    private final InputController input;
    private final ScreenCapture capture;
    private final UiTreeDumper dumper;
    private final Object uiaLock = new Object();
    private final AtomicBoolean running = new AtomicBoolean(true);
    private LocalServerSocket serverSocket;

    private Main(String version) {
        this.version = version;
        this.bridge = new UiAutomatorBridge();
        this.input = new InputController(this.bridge);
        this.capture = new ScreenCapture(this.bridge);
        this.dumper = new UiTreeDumper(this.bridge);
    }

    public static void main(String[] args) {
        String socketName = DEFAULT_SOCKET;
        String version = "dev";
        for (int i = 0; i < args.length; i++) {
            if ("--socket".equals(args[i]) && i + 1 < args.length) {
                socketName = args[++i];
            } else if ("--version".equals(args[i]) && i + 1 < args.length) {
                version = args[++i];
            }
        }

        if (Looper.myLooper() == null) {
            Looper.prepareMainLooper();
        }

        Main app = new Main(version);
        app.serve(socketName);
    }

    private void serve(String socketName) {
        try {
            this.serverSocket = new LocalServerSocket(socketName);
            System.out.println("FAST_ADB_AGENT_READY version=" + this.version
                    + " pid=" + Process.myPid()
                    + " sdk=" + Build.VERSION.SDK_INT
                    + " uia=" + this.bridge.isConnected());
            if (!this.bridge.isConnected() && this.bridge.getLastError() != null) {
                System.err.println("FAST_ADB_AGENT_UIA_WARN " + this.bridge.getLastError());
            }
            System.out.flush();
            System.err.flush();

            while (this.running.get()) {
                final LocalSocket client;
                try {
                    client = this.serverSocket.accept();
                } catch (IOException e) {
                    if (!this.running.get()) {
                        break;
                    }
                    continue;
                }
                Thread worker = new Thread(() -> handleClient(client), "fast-adb-client");
                worker.setDaemon(true);
                worker.start();
            }
        } catch (Throwable t) {
            System.err.println("FAST_ADB_AGENT_FATAL " + t.getClass().getName() + ": " + t.getMessage());
            t.printStackTrace(System.err);
            System.err.flush();
            System.exit(1);
        } finally {
            closeServerSocket();
            this.bridge.shutdown();
        }
    }

    private void handleClient(LocalSocket client) {
        try (LocalSocket sock = client;
             DataInputStream in = new DataInputStream(new BufferedInputStream(sock.getInputStream(), 32 * 1024));
             DataOutputStream out = new DataOutputStream(new BufferedOutputStream(sock.getOutputStream(), 64 * 1024))) {
            while (this.running.get()) {
                Protocol.Frame req;
                try {
                    req = Protocol.readFrame(in);
                } catch (EOFException eof) {
                    break;
                }
                dispatch(req.header, out);
            }
        } catch (Throwable ignored) {
            // Client ngat ket noi dot ngot la binh thuong
        }
    }

    private void dispatch(JSONObject req, DataOutputStream out) throws IOException, JSONException {
        String cmd = req.optString("cmd", "");
        try {
            switch (cmd) {
                case "ping": {
                    JSONObject data = new JSONObject();
                    data.put("pong", true);
                    data.put("version", this.version);
                    data.put("pid", Process.myPid());
                    data.put("sdk", Build.VERSION.SDK_INT);
                    data.put("uia", this.bridge.isConnected());
                    Protocol.writeOk(out, data, null);
                    break;
                }
                case "info": {
                    int[] dims = this.bridge.getDisplayDimensions();
                    JSONObject data = new JSONObject();
                    data.put("version", this.version);
                    data.put("pid", Process.myPid());
                    data.put("sdk", Build.VERSION.SDK_INT);
                    data.put("release", Build.VERSION.RELEASE);
                    data.put("model", Build.MODEL);
                    data.put("product", Build.PRODUCT);
                    data.put("device", Build.DEVICE);
                    data.put("width", dims[0]);
                    data.put("height", dims[1]);
                    data.put("rotation", dims[2]);
                    data.put("uia", this.bridge.isConnected());
                    if (this.bridge.getLastError() != null) {
                        data.put("uia_error", this.bridge.getLastError());
                    }
                    Protocol.writeOk(out, data, null);
                    break;
                }
                case "tap": {
                    float x = (float) req.getDouble("x");
                    float y = (float) req.getDouble("y");
                    long dur = req.optLong("duration_ms", 0);
                    boolean ok = this.input.tap(x, y, dur);
                    JSONObject data = new JSONObject().put("injected", ok);
                    Protocol.writeOk(out, data, null);
                    break;
                }
                case "double_tap": {
                    float x = (float) req.getDouble("x");
                    float y = (float) req.getDouble("y");
                    long interval = req.optLong("interval_ms", 80);
                    boolean ok = this.input.doubleTap(x, y, interval);
                    Protocol.writeOk(out, new JSONObject().put("injected", ok), null);
                    break;
                }
                case "long_press": {
                    float x = (float) req.getDouble("x");
                    float y = (float) req.getDouble("y");
                    long dur = req.optLong("duration_ms", 600);
                    boolean ok = this.input.longPress(x, y, dur);
                    Protocol.writeOk(out, new JSONObject().put("injected", ok), null);
                    break;
                }
                case "swipe": {
                    float x1 = (float) req.getDouble("x1");
                    float y1 = (float) req.getDouble("y1");
                    float x2 = (float) req.getDouble("x2");
                    float y2 = (float) req.getDouble("y2");
                    long dur = req.optLong("duration_ms", 250);
                    int steps = req.optInt("steps", 0);
                    boolean ok = this.input.swipe(x1, y1, x2, y2, dur, steps);
                    Protocol.writeOk(out, new JSONObject().put("injected", ok), null);
                    break;
                }
                case "key": {
                    String key = req.get("key").toString();
                    int meta = req.optInt("meta_state", 0);
                    boolean lp = req.optBoolean("long_press", false);
                    boolean ok = this.input.keyEvent(key, meta, lp);
                    Protocol.writeOk(out, new JSONObject().put("injected", ok), null);
                    break;
                }
                case "text": {
                    String text = req.getString("text");
                    boolean clear = req.optBoolean("clear", false);
                    String method;
                    synchronized (this.uiaLock) {
                        method = this.input.typeText(text, clear);
                    }
                    Protocol.writeOk(out, new JSONObject().put("method", method), null);
                    break;
                }
                case "screenshot": {
                    String fmt = req.optString("format", "jpeg");
                    int quality = req.optInt("quality", 80);
                    int maxWidth = req.optInt("max_width", 0);
                    ScreenCapture.CaptureResult res;
                    synchronized (this.uiaLock) {
                        res = this.capture.capture(fmt, quality, maxWidth);
                    }
                    Protocol.writeOk(out, res.metadata, res.bytes);
                    break;
                }
                case "ui_tree": {
                    String fmt = req.optString("format", "compact");
                    boolean compact = req.optBoolean("compact", true);
                    boolean interactiveOnly = req.optBoolean("interactive_only", false);
                    JSONObject tree;
                    synchronized (this.uiaLock) {
                        tree = this.dumper.dump(fmt, compact, interactiveOnly);
                    }
                    Protocol.writeOk(out, tree, null);
                    break;
                }
                case "find": {
                    JSONArray matches;
                    synchronized (this.uiaLock) {
                        matches = this.dumper.find(req);
                    }
                    Protocol.writeOk(out, new JSONObject().put("matches", matches).put("count", matches.length()), null);
                    break;
                }
                case "tap_element": {
                    JSONObject tapped = executeTapElement(req);
                    Protocol.writeOk(out, tapped, null);
                    break;
                }
                case "act": {
                    handleAct(req, out);
                    break;
                }
                case "shell": {
                    String shellCmd = req.getString("command");
                    Protocol.writeOk(out, runShell(shellCmd), null);
                    break;
                }
                case "shutdown": {
                    this.running.set(false);
                    Protocol.writeOk(out, new JSONObject().put("stopping", true), null);
                    closeServerSocket();
                    break;
                }
                default:
                    Protocol.writeError(out, "Unknown command: " + cmd);
                    break;
            }
        } catch (Throwable t) {
            Protocol.writeError(out, t.getClass().getSimpleName() + ": " + t.getMessage());
        }
    }

    private JSONObject executeTapElement(JSONObject query) throws JSONException {
        int[] center = null;
        JSONObject matchedNode = null;
        synchronized (this.uiaLock) {
            if (query.has("ref") && !query.isNull("ref")) {
                center = this.dumper.resolveRefCenter(query.getInt("ref"));
            }
            if (center == null) {
                JSONArray matches = this.dumper.find(query);
                if (matches.length() > 0) {
                    matchedNode = matches.getJSONObject(0);
                    JSONArray c = matchedNode.getJSONArray("center");
                    center = new int[]{c.getInt(0), c.getInt(1)};
                }
            }
        }
        if (center == null) {
            throw new IllegalStateException("Element not found for query: " + query.toString());
        }
        long dur = query.optLong("duration_ms", 0);
        boolean ok = this.input.tap(center[0], center[1], dur);
        JSONObject out = new JSONObject();
        out.put("injected", ok);
        out.put("x", center[0]);
        out.put("y", center[1]);
        if (matchedNode != null) {
            out.put("node", matchedNode);
        }
        return out;
    }

    private void handleAct(JSONObject req, DataOutputStream out) throws IOException, JSONException {
        JSONArray actions = req.getJSONArray("actions");
        JSONArray results = new JSONArray();
        byte[] finalPayload = null;
        long t0 = System.nanoTime();

        for (int i = 0; i < actions.length(); i++) {
            JSONObject step = actions.getJSONObject(i);
            String type = step.optString("type", "");
            JSONObject entry = new JSONObject().put("index", i).put("type", type);
            switch (type) {
                case "tap":
                    entry.put("injected", this.input.tap(
                            (float) step.getDouble("x"), (float) step.getDouble("y"), step.optLong("duration_ms", 0)));
                    break;
                case "double_tap":
                    entry.put("injected", this.input.doubleTap(
                            (float) step.getDouble("x"), (float) step.getDouble("y"), step.optLong("interval_ms", 80)));
                    break;
                case "long_press":
                    entry.put("injected", this.input.longPress(
                            (float) step.getDouble("x"), (float) step.getDouble("y"), step.optLong("duration_ms", 600)));
                    break;
                case "swipe":
                    entry.put("injected", this.input.swipe(
                            (float) step.getDouble("x1"), (float) step.getDouble("y1"),
                            (float) step.getDouble("x2"), (float) step.getDouble("y2"),
                            step.optLong("duration_ms", 250), step.optInt("steps", 0)));
                    break;
                case "key":
                    entry.put("injected", this.input.keyEvent(
                            step.get("key").toString(), step.optInt("meta_state", 0), step.optBoolean("long_press", false)));
                    break;
                case "text":
                    synchronized (this.uiaLock) {
                        entry.put("method", this.input.typeText(step.getString("text"), step.optBoolean("clear", false)));
                    }
                    break;
                case "tap_element":
                    entry.put("result", executeTapElement(step));
                    break;
                case "sleep":
                    long ms = Math.max(0, step.optLong("ms", 100));
                    SystemClock.sleep(ms);
                    entry.put("slept_ms", ms);
                    break;
                case "ui_tree":
                    synchronized (this.uiaLock) {
                        entry.put("ui_tree", this.dumper.dump(
                                step.optString("format", "compact"),
                                step.optBoolean("compact", true),
                                step.optBoolean("interactive_only", false)));
                    }
                    break;
                case "screenshot":
                    synchronized (this.uiaLock) {
                        ScreenCapture.CaptureResult cap = this.capture.capture(
                                step.optString("format", "jpeg"),
                                step.optInt("quality", 80),
                                step.optInt("max_width", 1024));
                        entry.put("screenshot", cap.metadata);
                        finalPayload = cap.bytes;
                    }
                    break;
                default:
                    throw new IllegalArgumentException("Unknown action step type: " + type);
            }
            results.put(entry);
        }

        JSONObject resp = new JSONObject();
        resp.put("steps", results);
        resp.put("total_ms", Math.round((System.nanoTime() - t0) / 10_000.0) / 100.0);
        Protocol.writeOk(out, resp, finalPayload);
    }

    private static JSONObject runShell(String cmd) throws IOException, InterruptedException, JSONException {
        ProcessBuilder pb = new ProcessBuilder("/system/bin/sh", "-c", cmd);
        java.lang.Process proc = pb.start();
        byte[] stdout = readAll(proc.getInputStream());
        byte[] stderr = readAll(proc.getErrorStream());
        int code = proc.waitFor();
        JSONObject data = new JSONObject();
        data.put("stdout", new String(stdout, StandardCharsets.UTF_8));
        data.put("stderr", new String(stderr, StandardCharsets.UTF_8));
        data.put("exit_code", code);
        return data;
    }

    private static byte[] readAll(InputStream in) throws IOException {
        ByteArrayOutputStream baos = new ByteArrayOutputStream(1024);
        byte[] buf = new byte[4096];
        int n;
        while ((n = in.read(buf)) >= 0) {
            baos.write(buf, 0, n);
        }
        return baos.toByteArray();
    }

    private void closeServerSocket() {
        if (this.serverSocket != null) {
            try {
                this.serverSocket.close();
            } catch (IOException ignored) {
            }
            this.serverSocket = null;
        }
    }
}
