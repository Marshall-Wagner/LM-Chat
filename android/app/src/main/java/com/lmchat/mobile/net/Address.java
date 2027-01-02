package com.lmchat.mobile.net;

import java.util.Collection;
import java.util.Locale;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** What can be told from the address of a server, as the user typed it. */
public final class Address {
    private static final Pattern VERSION = Pattern.compile("v\\d.*");
    private static final Pattern IPV4 = Pattern.compile("\\d{1,3}(\\.\\d{1,3}){3}");
    private static final Pattern PORT = Pattern.compile(":(\\d+)$");
    private static final String[] HOME_NAMES = {".local", ".lan", ".home", ".internal", ".localhost"};

    private Address() {}

    /**
     * The address for a request. Most servers expect /v1 in it, which people often leave out. If
     * the address already names a version (/v4, /v1beta/openai), it is used as it is.
     */
    public static String endpoint(String address, String path) {
        String base = withoutSlash(address);
        String[] folders = afterScheme(base).split("/");
        for (int i = 1; i < folders.length; i++) {
            if (VERSION.matcher(folders[i]).matches()) {
                return base + "/" + path;
            }
        }
        return base + "/v1/" + path;
    }

    /** Where LM Studio tells more about its models, or null if the server can't be LM Studio. */
    public static String lmStudioModels(String address) {
        String base = withoutSlash(address);
        String root = base.endsWith("/v1") ? base.substring(0, base.length() - 3) : base;
        return afterScheme(root).contains("/") ? null : root + "/api/v0/models";
    }

    public static boolean isOnHost(String address, String host) {
        return host(address).equals(host);
    }

    /** Whether others could read what is sent: no encryption, and not in the home network. */
    public static boolean isExposed(String address) {
        return address.trim().toLowerCase(Locale.ROOT).startsWith("http://") && !isLocal(address);
    }

    /** On a phone, localhost is the phone itself and not the computer with the server. */
    public static boolean isThisPhone(String address) {
        String host = host(address);
        return host.equals("localhost") || host.endsWith(".localhost") || host.equals("::1") || host.startsWith("127.") && IPV4.matcher(host).matches();
    }

    /** Whether an address is on this phone or in the home network. */
    public static boolean isLocal(String address) {
        String host = host(address);
        if (isThisPhone(address)) {
            return true;
        }
        if (host.contains(":")) {
            // fc00::/7 and fe80::/10
            return host.matches("f[cd][0-9a-f]{2}:.*") || host.matches("fe[89ab][0-9a-f]:.*");
        }
        if (IPV4.matcher(host).matches()) {
            String[] parts = host.split("\\.");
            int first = Integer.parseInt(parts[0]);
            int second = Integer.parseInt(parts[1]);
            return first == 10
                    || (first == 172 && second >= 16 && second < 32)
                    || (first == 192 && second == 168)
                    || (first == 169 && second == 254);
        }
        if (!host.contains(".")) {
            return !host.isEmpty();
        }
        for (String end : HOME_NAMES) {
            if (host.endsWith(end)) {
                return true;
            }
        }
        return false;
    }

    /**
     * Whether two addresses lead to the same server. The computer calls itself localhost, which a
     * phone can't, and the /v1 at the end is optional.
     */
    public static boolean isSameServer(String one, String other) {
        boolean sameHost = host(one).equals(host(other)) || (isThisPhone(one) || isThisPhone(other)) && isLocal(one) && isLocal(other);
        return sameHost && withoutHost(one).equals(withoutHost(other));
    }

    /**
     * Where an address leads to, as a text to compare. All addresses of the computer count as the
     * same: those in {@code computer}, and localhost.
     */
    public static String place(String address, Collection<String> computer) {
        String host = host(address);
        return (isThisPhone(address) || computer.contains(host) ? "localhost" : host) + " " + withoutHost(address);
    }

    /** The same address with another host. Only for those without a {@link #problem}. */
    public static String withHost(String address, String host) {
        int start = address.indexOf("://") + 3;
        int end = start;
        while (end < address.length() && "/?#".indexOf(address.charAt(end)) < 0) {
            end++;
        }
        start = Math.max(start, address.lastIndexOf('@', end - 1) + 1);
        int colon = address.indexOf(':', Math.max(start, address.lastIndexOf(']', end - 1)));
        return address.substring(0, start) + host + address.substring(colon < 0 || colon > end ? end : colon);
    }

    /** Whether there is a name and password in an address. */
    public static boolean hasPassword(String address) {
        return afterScheme(address).split("[/?#]", 2)[0].contains("@");
    }

    /** Scheme, port and path */
    private static String withoutHost(String address) {
        String base = withoutSlash(address);
        base = base.endsWith("/v1") ? base.substring(0, base.length() - 3) : base;
        String scheme = base.split("://", 2)[0].toLowerCase(Locale.ROOT);
        String[] parts = afterScheme(base).split("/", 2);
        Matcher port = PORT.matcher(parts[0]);
        return scheme + ":" + (port.find() ? port.group(1) : scheme.equals("https") ? "443" : "80") + "/" + (parts.length > 1 ? parts[1] : "");
    }

    /** What is wrong with an address, or null if it can be used. */
    public static String problem(String address) {
        String text = address.trim().toLowerCase(Locale.ROOT);
        if (!text.startsWith("http://") && !text.startsWith("https://")) {
            return "The address has to start with http:// or https://";
        }
        if (host(text).isEmpty() || text.contains(" ")) {
            return "This is not a complete address.";
        }
        return null;
    }

    /** The computer in an address, without its port. */
    public static String host(String address) {
        String rest = afterScheme(address.trim().toLowerCase(Locale.ROOT)).split("[/?#]", 2)[0];
        // In http://localhost@example.com, the server is example.com.
        rest = rest.substring(rest.lastIndexOf('@') + 1);
        if (rest.startsWith("[")) {
            return rest.substring(1).split("]", 2)[0];
        }
        return rest.split(":", 2)[0];
    }

    private static String afterScheme(String address) {
        int at = address.indexOf("://");
        return at < 0 ? address : address.substring(at + 3);
    }

    private static String withoutSlash(String address) {
        return address.trim().replaceAll("/+$", "");
    }
}
