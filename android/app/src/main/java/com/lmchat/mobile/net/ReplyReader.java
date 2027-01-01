package com.lmchat.mobile.net;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Puts a reply together from the lines a server streams. */
public final class ReplyReader {
    /** What a line was about. */
    public enum Event {
        /** Nothing for the user. */
        NONE,
        /** More text, see `text`. */
        TEXT,
        /** The model is reasoning, which is not part of the reply. */
        THINKING,
        /** That was all. */
        END,
    }

    /** The server reported an error in the middle of a reply. */
    public static final class ServerError extends Exception {
        ServerError(String message) {
            super(message);
        }
    }

    private final StringBuilder text = new StringBuilder();
    private Long tokens;
    private Double reportedSpeed;
    private int pieces;
    private long firstPiece;
    private long lastPiece;

    /** Takes in one line. `now` is the time in milliseconds. */
    public Event add(String line, long now) throws ServerError {
        String trimmed = line.trim();
        if (!trimmed.startsWith("data:")) {
            return Event.NONE;
        }
        String data = trimmed.substring(5).trim();
        if (data.equals("[DONE]")) {
            return Event.END;
        }
        JSONObject json;
        try {
            json = new JSONObject(data);
        } catch (JSONException e) {
            return Event.NONE;
        }
        if (!json.isNull("error")) {
            throw new ServerError(errorOf(json));
        }
        readStats(json);
        Event event = readDelta(json);
        if (event != Event.NONE) {
            pieces++;
            lastPiece = now;
            if (pieces == 1) {
                firstPiece = now;
            }
        }
        return event;
    }

    private void readStats(JSONObject json) {
        JSONObject usage = json.optJSONObject("usage");
        if (usage != null && !usage.isNull("completion_tokens")) {
            tokens = usage.optLong("completion_tokens");
        }
        // LM Studio and llama.cpp can report the speed themselves.
        JSONObject stats = json.optJSONObject("stats");
        JSONObject timings = json.optJSONObject("timings");
        double speed = stats != null ? stats.optDouble("tokens_per_second") : Double.NaN;
        if (Double.isNaN(speed) && timings != null) {
            speed = timings.optDouble("predicted_per_second");
        }
        if (!Double.isNaN(speed)) {
            reportedSpeed = speed;
        }
    }

    private Event readDelta(JSONObject json) {
        JSONArray choices = json.optJSONArray("choices");
        JSONObject choice = choices == null ? null : choices.optJSONObject(0);
        JSONObject delta = choice == null ? null : choice.optJSONObject("delta");
        if (delta == null) {
            return Event.NONE;
        }
        String more = textIn(delta, "content");
        if (!more.isEmpty()) {
            text.append(more);
            return Event.TEXT;
        }
        boolean thinking = !textIn(delta, "reasoning_content").isEmpty() || !textIn(delta, "reasoning").isEmpty();
        return thinking ? Event.THINKING : Event.NONE;
    }

    /** optString alone would turn null into the word "null". */
    private static String textIn(JSONObject json, String field) {
        return json.opt(field) instanceof String value ? value : "";
    }

    public String text() {
        return text.toString();
    }

    public boolean isEmpty() {
        return pieces == 0;
    }

    /** As counted by the server, reasoning included. Null if it doesn't say. */
    public Long tokens() {
        return tokens;
    }

    /** Tokens per second, or null if the reply is too short to measure. */
    public Double speed() {
        if (reportedSpeed != null) {
            return reportedSpeed;
        }
        // Without a token count, assume one token per piece, as most servers send.
        long count = tokens != null ? tokens : pieces;
        long elapsed = lastPiece - firstPiece;
        // The clock starts when the first token arrives, so that one doesn't count.
        return count > 1 && elapsed >= 50 ? (count - 1) * 1000.0 / elapsed : null;
    }

    /** The message in an error from a server, which comes in several shapes. */
    public static String errorOf(JSONObject json) {
        Object error = json.opt("error");
        if (error instanceof JSONObject details && !textIn(details, "message").isEmpty()) {
            return textIn(details, "message");
        }
        return error instanceof String message && !message.isEmpty() ? message : "unknown error";
    }
}
