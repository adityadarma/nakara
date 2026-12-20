# Crypt

`nakara-crypt` mengenkripsi string, bytes, dan nilai field terserialisasi menggunakan AES-256-GCM. Semua ciphertext mempunyai format versioned `nakara:v1:<key-id>:<nonce>:<ciphertext>` dengan base64url tanpa padding. Format ini memuat autentikasi; ciphertext yang diubah atau dipindahkan ke context lain gagal didekripsi.

Aktifkan feature `crypt`, lalu gunakan `nakara add crypt` untuk membuat `src/config/crypt.rs` dan mendaftarkan `CryptProvider`. Secret aplikasi berasal dari `APP_KEY`, dibaca di `src/config/app.rs` sebagai bagian `nakara::core::ApplicationConfig`.

`APP_KEY` harus memiliki setidaknya **32 byte acak**. Simpan di secret manager atau environment deployment, bukan repository. `nakara-crypt` menurunkan key AES-256-GCM secara domain-separated dari nilai tersebut. Contoh pembuatan key:

```bash
openssl rand -base64 48 | tr -d '\n'
```

```rust,ignore
use nakara::crypt::Crypt;

fn protect(crypt: &Crypt) -> Result<(), nakara::crypt::CryptError> {
    let email = crypt.encrypt_string("person@example.test")?;
    let original = crypt.decrypt_string(&email)?;

    // Context mencegah ciphertext untuk satu field dipindahkan ke field lain.
    let encrypted_profile = crypt.encrypt_value(&profile, b"users.profile")?;
    let profile: Profile = crypt.decrypt_value(&encrypted_profile, b"users.profile")?;
    Ok(())
}
```

Mengganti `APP_KEY` membuat ciphertext lama tidak bisa dibuka. Rencanakan migrasi data sebelum rotasi dan simpan backup key lama hanya selama migrasi berlangsung. Error tidak pernah memuat key, plaintext, ciphertext, atau detail backend.
