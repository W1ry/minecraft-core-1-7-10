# Golden-vector generators

`McCoreGolden.java` produces `crates/mc-core/tests/golden/vectors.rs`, the
expected values for the `mc-core` parity tests. It is compiled against the
decompiled vanilla 1.7.10 sources, so every value comes from the original
classes (`MathHelper`, `NBT*`, `CompressedStreamTools`, `IChatComponent`,
`CryptManager`, …) running on a real JVM. The Rust tests never compare against
hand-written expectations.

## Requirements

- JDK 17+ (vectors were generated on Eclipse Adoptium 21.0.13.1; number
  formatting follows the JDK 19+ `Double.toString` specification).
- The MCP 9.08 workspace from `CLAUDE.md` §4 (`C:\Users\User\Desktop\1710`):
  decompiled sources in `src/minecraft` and the libraries in `jars/libraries`.
- `assets/minecraft/lang/en_US.lang` extracted from `jars/versions/1.7.10/1.7.10.jar`
  (`StringTranslate` loads it during static initialisation).

## Regenerating (Git Bash)

```sh
MCP=/c/Users/User/Desktop/1710
OUT=$(cygpath -m "$(mktemp -d)")   # Windows-style path the JVM can read
CP="$(find $MCP/jars/libraries -name '*.jar' | xargs -n1 cygpath -m | tr '\n' ';')"
(cd "$OUT" && unzip -q "$MCP/jars/versions/1.7.10/1.7.10.jar" 'assets/minecraft/lang/en_US.lang')
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)" \
      -d "$OUT/classes" tools/golden-java/McCoreGolden.java
java -cp "$OUT/classes;$OUT;$CP" McCoreGolden crates/mc-core/tests/golden/vectors.rs
cargo test -p mc-core --test golden
```

`javac` prints deprecation/unchecked notes for the vanilla sources; they are
expected. On Linux/macOS use `:` as the classpath separator and drop `cygpath`.

## Notes

- `javac -sourcepath` compiles only the vanilla classes the generator reaches
  (roughly the NBT, chat, math and crypto packages plus their dependencies).
- The RSA vectors use a freshly generated key pair and random PKCS#1 padding, so
  those constants change on every run; the test only requires that Rust decrypts
  Java's ciphertext and re-encodes Java's public key byte-for-byte.
- Everything else is deterministic, so a regeneration that changes any other
  constant indicates a behaviour difference in the reference sources or JDK.
