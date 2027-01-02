package com.lmchat.mobile.sync;

import com.lmchat.mobile.crypto.Hex;
import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.InterfaceAddress;
import java.net.NetworkInterface;
import java.net.SocketTimeoutException;
import java.nio.ByteBuffer;
import java.util.Collections;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;
import kotlin.Pair;

/**
 * Asks in the home network where a paired computer is. Only that computer answers, with its port.
 * Nobody has to be believed here: whoever answers still has to show that it has the key.
 */
public final class Finder {
    private static final int PORT = 47113;
    private static final byte[] QUESTION = {'L', 'M', 'C', 'F', 1};
    private static final byte[] ANSWER = {'L', 'M', 'C', 'A', 1};
    private static final int TRIES = 2;
    private static final int WAIT_MS = 600;

    private Finder() {}

    /** Address and port, or null if there is no answer. */
    public static Pair<String, Integer> find(String id, List<String> lastHosts) {
        return find(id, lastHosts, PORT);
    }

    static Pair<String, Integer> find(String id, List<String> lastHosts, int askedPort) {
        byte[] name = Hex.decode(id);
        byte[] question = ByteBuffer.allocate(QUESTION.length + name.length).put(QUESTION).put(name).array();
        byte[] expected = ByteBuffer.allocate(ANSWER.length + name.length).put(ANSWER).put(name).array();
        try (DatagramSocket socket = new DatagramSocket()) {
            socket.setBroadcast(true);
            Set<InetAddress> places = places(lastHosts);
            for (int i = 0; i < TRIES; i++) {
                for (InetAddress place : places) {
                    try {
                        socket.send(new DatagramPacket(question, question.length, place, askedPort));
                    } catch (IOException e) {
                        // Not every network can be reached.
                    }
                }
                Integer port;
                DatagramPacket answer = new DatagramPacket(new byte[64], 64);
                long end = System.nanoTime() + WAIT_MS * 1_000_000L;
                while ((port = receive(socket, answer, expected, end)) != null) {
                    if (port > 0) {
                        return new Pair<>(answer.getAddress().getHostAddress(), port);
                    }
                }
            }
        } catch (IOException | SecurityException e) {
            // The addresses from before are tried instead.
        }
        return null;
    }

    /** The port from an answer, 0 if it was something else, or null if the time is over. */
    private static Integer receive(DatagramSocket socket, DatagramPacket packet, byte[] expected, long end) throws IOException {
        int left = (int) ((end - System.nanoTime()) / 1_000_000);
        if (left <= 0) {
            return null;
        }
        socket.setSoTimeout(left);
        packet.setLength(64);
        try {
            socket.receive(packet);
        } catch (SocketTimeoutException e) {
            return null;
        }
        ByteBuffer answer = ByteBuffer.wrap(packet.getData(), 0, packet.getLength());
        if (answer.remaining() != expected.length + 2 || !answer.slice().limit(expected.length).equals(ByteBuffer.wrap(expected))) {
            return 0;
        }
        return answer.getShort(expected.length) & 0xffff;
    }

    /** Where the computer was before, and everyone in the networks of this phone. */
    private static Set<InetAddress> places(List<String> lastHosts) throws IOException {
        Set<InetAddress> places = new LinkedHashSet<>();
        for (String host : lastHosts) {
            places.add(InetAddress.getByName(host));
        }
        for (NetworkInterface network : Collections.list(NetworkInterface.getNetworkInterfaces())) {
            for (InterfaceAddress address : network.getInterfaceAddresses()) {
                if (address.getBroadcast() != null && address.getAddress().isSiteLocalAddress()) {
                    places.add(address.getBroadcast());
                }
            }
        }
        return places;
    }
}
