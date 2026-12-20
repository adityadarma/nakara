# Mail

`nakara-mail` menangani pengiriman email lewat transport bernama. Aktifkan fitur `mail` pada `nakara`, lalu daftarkan loader `MailConfig` dan `MailProvider`. `nakara add mail` memasang template `src/config/mail.rs`, provider, dan contoh variabel lingkungan secara otomatis.

Transport bawaan:

| Transport | Penggunaan |
| --- | --- |
| `smtp` | Pengiriman SMTP asinkron; STARTTLS (bawaan), TLS langsung, atau tanpa enkripsi untuk server lokal. Autentikasi hanya diizinkan dengan TLS. |
| `sendmail` | Program sendmail lokal; path executable tanpa argumen shell. |
| `log` | Memvalidasi pesan dan mencatat peristiwa tanpa alamat, subjek, atau isi; **tidak mengirim** email. |
| `array` | Menampung pesan di memori untuk pengujian; **tidak mengirim** email. |
| `fail` | Mengembalikan kegagalan untuk menguji jalur error. |
| `custom` | Implementasi `MailTransport` milik aplikasi, didaftarkan lewat `MailProvider::extend`. Cocok untuk API penyedia email. |

Contoh mengirim dari service yang menerima `MailManager`:

```rust,ignore
use nakara::mail::{MailManager, MailMessage};

async fn send_welcome(mail: &MailManager) -> Result<(), nakara::mail::MailError> {
    let message = MailMessage::new("Team <team@example.com>", "user@example.com", "Welcome")
        .text("Welcome to the team")
        .html("<p>Welcome to the team</p>")
        .attach("guide.pdf", "application/pdf", std::fs::read("guide.pdf").unwrap());
    mail.default_mailer().send(&message).await
}
```

`smtp` dan `sendmail` memerlukan feature `mail-smtp` atau `mail-sendmail` pada `nakara`; tanpa feature itu tipe `SmtpConfig`/`SendmailConfig` tidak tersedia. Transport `log`, `array`, dan `fail` selalu ada.

Pilih transport dengan `MAIL_MAILER=log|smtp|sendmail|array|fail`. SMTP memakai `MAIL_HOST`, `MAIL_PORT` (opsional: 587 untuk STARTTLS, 465 untuk TLS, 25 tanpa enkripsi), `MAIL_ENCRYPTION=starttls|tls|none`, serta pasangan `MAIL_USERNAME` dan `MAIL_PASSWORD` bila diperlukan. `MAIL_SENDMAIL_COMMAND` mengatur path executable sendmail. Jangan gunakan `none` di lingkungan produksi; opsi ini hanya untuk SMTP lokal tanpa kredensial. Error transport sengaja tidak memuat balasan server ataupun isi pesan.

`MailManager::mailer("nama")` memilih transport lain. Untuk tes, `ArrayMailer::messages()` mengembalikan pesan yang tersimpan; saat memakai trait object, buat `Arc<ArrayMailer>` sendiri dan daftarkan sebagai transport custom untuk memeriksa isinya. Pengiriman terjadi saat `send` di-`await`; penjadwalan ulang atau antrean kerja tetap menjadi tanggung jawab aplikasi atau `nakara-queue`.
