/**
 * [INPUT]: depends on org.json.JSONObject, java.io.DataInputStream, java.io.DataOutputStream, java.nio.charset.StandardCharsets
 * [OUTPUT]: provides Protocol.Frame, readFrame, writeFrame, writeOk, writeError for binary-framed JSON RPC
 * [POS]: wire codec within device-agent; shared by Main and matched byte-for-byte by fast-adb-core/src/agent_protocol.rs
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
package com.fastadb.agent;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;

public final class Protocol {
    public static final int MAX_HEADER_BYTES = 4 * 1024 * 1024;
    public static final int MAX_PAYLOAD_BYTES = 64 * 1024 * 1024;
    public static final byte[] EMPTY_BYTES = new byte[0];

    private Protocol() {}

    // --- Khung tin nhan: [4B BE headerLen][UTF-8 JSON][4B BE payloadLen][bytes] ---
    public static final class Frame {
        public final JSONObject header;
        public final byte[] payload;

        public Frame(JSONObject header, byte[] payload) {
            this.header = header;
            this.payload = payload != null ? payload : EMPTY_BYTES;
        }
    }

    public static Frame readFrame(DataInputStream in) throws IOException, JSONException {
        int headerLen = in.readInt();
        if (headerLen <= 0 || headerLen > MAX_HEADER_BYTES) {
            throw new IOException("Invalid header length: " + headerLen);
        }
        byte[] headerBytes = new byte[headerLen];
        in.readFully(headerBytes);
        String jsonText = new String(headerBytes, StandardCharsets.UTF_8);
        JSONObject header = new JSONObject(jsonText);

        int payloadLen = in.readInt();
        if (payloadLen < 0 || payloadLen > MAX_PAYLOAD_BYTES) {
            throw new IOException("Invalid payload length: " + payloadLen);
        }
        byte[] payload = payloadLen > 0 ? new byte[payloadLen] : EMPTY_BYTES;
        if (payloadLen > 0) {
            in.readFully(payload);
        }
        return new Frame(header, payload);
    }

    public static void writeFrame(DataOutputStream out, JSONObject header, byte[] payload) throws IOException {
        byte[] headerBytes = header.toString().getBytes(StandardCharsets.UTF_8);
        byte[] body = payload != null ? payload : EMPTY_BYTES;
        synchronized (out) {
            out.writeInt(headerBytes.length);
            out.write(headerBytes);
            out.writeInt(body.length);
            if (body.length > 0) {
                out.write(body);
            }
            out.flush();
        }
    }

    public static void writeOk(DataOutputStream out, JSONObject data, byte[] payload) throws IOException, JSONException {
        JSONObject resp = new JSONObject();
        resp.put("ok", true);
        resp.put("data", data != null ? data : new JSONObject());
        writeFrame(out, resp, payload);
    }

    public static void writeError(DataOutputStream out, String message) throws IOException, JSONException {
        JSONObject resp = new JSONObject();
        resp.put("ok", false);
        resp.put("error", message != null ? message : "unknown error");
        writeFrame(out, resp, EMPTY_BYTES);
    }
}
