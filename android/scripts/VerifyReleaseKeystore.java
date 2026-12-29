import java.io.File;
import java.security.KeyStore;

public final class VerifyReleaseKeystore {
	private VerifyReleaseKeystore() {
	}

	public static void main(String[] args) throws Exception {
		String path = required("KESSEL_KEYSTORE_PATH");
		String alias = required("ANDROID_KEY_ALIAS");
		char[] storePassword = required("ANDROID_KEYSTORE_PASSWORD").toCharArray();
		char[] keyPassword = required("ANDROID_KEY_PASSWORD").toCharArray();
		KeyStore keyStore = KeyStore.getInstance(new File(path), storePassword);
		if (!keyStore.containsAlias(alias)) {
			throw new IllegalStateException("Signing alias not found in keystore: " + alias);
		}
		if (!keyStore.isKeyEntry(alias)) {
			throw new IllegalStateException("Signing alias is not a private key entry: " + alias);
		}
		if (keyStore.getKey(alias, keyPassword) == null) {
			throw new IllegalStateException("No private key for signing alias: " + alias);
		}
		System.out.println("Release signing key verified for alias " + alias);
	}

	private static String required(String name) {
		String value = System.getenv(name);
		if (value == null || value.isBlank()) {
			throw new IllegalStateException("Missing required environment variable: " + name);
		}
		return value;
	}
}
