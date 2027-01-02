package com.lmchat.mobile.net;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

public class AddressTest {
    @Test
    public void theVersionIsAddedIfItIsMissing() {
        for (String address : new String[] {"http://pc:1234", "http://pc:1234/", "http://pc:1234/v1", " http://pc:1234/v1/ "}) {
            assertEquals("http://pc:1234/v1/models", Address.endpoint(address, "models"));
        }
        assertEquals("https://openrouter.ai/api/v1/models", Address.endpoint("https://openrouter.ai/api/v1", "models"));
        assertEquals("https://api.z.ai/api/paas/v4/models", Address.endpoint("https://api.z.ai/api/paas/v4/", "models"));
        assertEquals("https://g.example/v1beta/openai/models", Address.endpoint("https://g.example/v1beta/openai", "models"));
        assertEquals("https://v2.example.com/value/v1/models", Address.endpoint("https://v2.example.com/value", "models"));
    }

    @Test
    public void lmStudioIsOnlyAskedWhereItCouldBe() {
        assertEquals("http://pc:1234/api/v0/models", Address.lmStudioModels("http://pc:1234/v1/"));
        assertEquals("http://pc:1234/api/v0/models", Address.lmStudioModels("http://pc:1234"));
        assertNull(Address.lmStudioModels("https://openrouter.ai/api/v1"));
    }

    @Test
    public void addressesWithoutEncryption() {
        for (String exposed : new String[] {
            "http://api.example.com/v1", " HTTP://8.8.8.8:1234/v1", "http://localhost@evil.example/v1", "http://evil.example?x.local", "http://172.32.0.1", "http://127.0.0.1.example.com",
        }) {
            assertTrue(exposed, Address.isExposed(exposed));
        }
        for (String fine : new String[] {
            "https://api.example.com/v1", "http://localhost:1234/v1", "http://192.168.1.20:1234", "http://10.0.2.2:1234", "http://172.20.0.5", "http://my-pc:1234/v1", "http://my-pc.local", "http://[::1]:1234", "http://[fd00::5]:1234", "http://[fe80::5]",
        }) {
            assertFalse(fine, Address.isExposed(fine));
        }
    }

    @Test
    public void localhostIsThePhone() {
        assertTrue(Address.isThisPhone("http://localhost:1234/v1") && Address.isThisPhone("http://127.0.0.1:1234") && Address.isThisPhone("http://[::1]"));
        assertFalse(Address.isThisPhone("http://192.168.1.20:1234") || Address.isThisPhone("http://localhost.example.com"));
    }

    @Test
    public void theSameServerUnderTwoNames() {
        String[][] same = {
            {"http://192.168.1.20:1234", "http://192.168.1.20:1234/v1/"},
            {"http://localhost:1234/v1", "http://192.168.1.20:1234"},
            {"https://API.example.com/v1", "https://api.example.com:443"},
        };
        for (String[] pair : same) {
            assertTrue(pair[0], Address.isSameServer(pair[0], pair[1]) && Address.isSameServer(pair[1], pair[0]));
        }
        String[][] different = {
            {"http://192.168.1.20:1234", "http://192.168.1.21:1234"},
            {"http://localhost:1234", "http://192.168.1.20:11434"},
            {"http://localhost:1234", "http://api.example.com:1234"},
            {"https://api.example.com/v1", "http://api.example.com/v1"},
            {"https://api.example.com/v1", "https://api.example.com/other/v1"},
        };
        for (String[] pair : different) {
            assertFalse(pair[0], Address.isSameServer(pair[0], pair[1]));
        }
    }

    @Test
    public void incompleteAddressesAreExplained() {
        for (String bad : new String[] {"", "192.168.1.20:1234", "ftp://x", "http://", "http:// pc", "https:///v1"}) {
            assertNotNull(bad, Address.problem(bad));
        }
        assertNull(Address.problem(" http://192.168.1.20:1234 "));
    }

    @Test
    public void hostsAreComparedAsAWhole() {
        assertTrue(Address.isOnHost("https://api.anthropic.com/v1", "api.anthropic.com"));
        assertFalse(Address.isOnHost("https://api.anthropic.com.example.org/v1", "api.anthropic.com"));
    }
}
