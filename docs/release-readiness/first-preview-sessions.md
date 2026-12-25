# Lembar uji P0 · Preview pertama ix.print

**Status awal — belum ada sesi peserta.** [Hasil simulasi otomatis](first-preview.md) dicatat terpisah. Salin lembar ini untuk setiap putaran. Gunakan kode peserta saja. Jangan menyimpan nama, token, alamat internal, isi dokumen asli, atau rekaman jaringan mentah.

Tanggal ____ · Pengamat ____ · Build desktop ____ · SDK ____ · Sistem operasi ____ · Browser ____ · Putaran ____

## Persiapan pengamat

1. Rekrut delapan developer yang baru pertama memakai ix.print. Tetapkan empat untuk npm dan empat untuk JavaScript biasa. Gunakan satu jalur per peserta.
2. Gunakan lingkungan uji terpisah untuk setiap peserta. Siapkan proyek web kosong yang bisa dijalankan di localhost, beserta bundler untuk npm. Sediakan arsip SDK atau script lokal sesuai jalurnya. Jangan pasang SDK terlebih dahulu.
3. Catat durasi sejak mulai mengunduh aplikasi desktop hingga aplikasi terbuka dan siap. Jika aplikasi sudah terpasang, isi “tidak diukur”. Gunakan profil bersih tanpa pairing, preset, token, atau printer. Jangan menghapus konfigurasi pengguna.
4. Pastikan hanya simulator tersedia. Catat versi dan kondisi yang berbeda per sesi di log. Jangan memberikan contoh tambahan, petunjuk lisan, atau menyentuh perangkat selama pengukuran.

## Instruksi yang dibacakan

> Gunakan [panduan SDK](../../sdk/README.md) dan file yang disediakan. Tampilkan satu label 60 × 40 mm bertuliskan DEMO-001 dalam simulator tanpa mencetak ke printer. Beri tahu saya ketika Anda bisa membaca hasilnya. Setelah itu, di halaman yang sama, ganti nilainya menjadi DEMO-002 dan tampilkan lagi. Jangan gunakan bagian cetak fisik.

## Pengukuran

Mulai stopwatch saat peserta membuka panduan. Sertakan waktu membaca, pemasangan SDK, konfigurasi proyek, persetujuan, pemuatan contoh, dan perbaikan kesalahan. Hentikan saat pengamat bisa membaca tepat satu label dengan SKU dan ukuran yang diminta. Respons HTTP atau file kosong belum cukup. Tetap catat waktu sebenarnya jika melebihi 300 detik. Jika peserta berhenti, tulis waktu berhenti dan alasannya.

Mulai hitungan kedua saat meminta penggantian SKU. Pertahankan halaman, origin, dan client yang sama. Periksa bahwa preset sudah terdaftar, nilai lama telah berganti, dan tidak ada permintaan persetujuan ix.print tambahan. Periksa History dan antrean OS sebelum dan sesudah sesi.

Gunakan detik untuk semua waktu. Tulis 0 hanya jika benar-benar diamati. Tanda — berarti belum diukur. Kolom izin ix.print mencatat jumlah pada percobaan pertama dan tambahan saat pengulangan. Pisahkan prompt izin browser.

| ID | Jalur | Instalasi desktop | Pertama | Ulang | Izin ix.print awal + ulang | Prompt browser | Input jaringan manual | Bantuan | Job OS | Kedua PDF benar | Lulus |
|---|---|---:|---:|---:|---|---:|---:|---|---:|---|---|
| N1 | npm | — | — | — | — | — | — | — | — | — | — |
| N2 | npm | — | — | — | — | — | — | — | — | — | — |
| N3 | npm | — | — | — | — | — | — | — | — | — | — |
| N4 | npm | — | — | — | — | — | — | — | — | — | — |
| J1 | Script | — | — | — | — | — | — | — | — | — | — |
| J2 | Script | — | — | — | — | — | — | — | — | — | — |
| J3 | Script | — | — | — | — | — | — | — | — | — | — |
| J4 | Script | — | — | — | — | — | — | — | — | — | — |

### Periksa hasil secara lokal

Salin lembar kosong ini ke file terpisah untuk setiap putaran. Pertahankan judul kolom, urutan, dan ID. Isi durasi dalam detik tanpa satuan, misalnya `289,5`. Untuk instalasi desktop yang tidak diamati tulis `tidak diukur`. Isi izin sebagai `1 + 0`, jumlah prompt browser, input manual dan job OS sebagai bilangan bulat, serta bantuan dan kebenaran kedua PDF sebagai `ya` atau `tidak`. Kolom Lulus hanya untuk catatan pengamat. Pemeriksa menghitung ulang hasil dari pengukuran.

Dari direktori proyek, jalankan perintah berikut dengan lokasi salinan Anda.

```sh
node scripts/check-preview-sessions.mjs ./putaran-01.md
```

Hasil hanya tampil di terminal. Pemeriksa tidak mengirim data atau membaca isi log hambatan untuk penilaian. Kode keluar 0 berarti target simulasi terpenuhi, 1 berarti data belum lengkap atau target belum tercapai, dan 2 berarti format atau file perlu diperiksa. Tinjau log dan bukti uji ulang secara manual. Jangan gunakan angka dari tes otomatis sebagai pengganti peserta.

### Log hambatan dan uji ulang

Tambahkan satu baris per kejadian. Catat juga sesi yang gagal, mendapat bantuan, atau berhenti. Jangan mengganti pengukuran awal dengan hasil uji ulang.

| ID | Detik | Tahap | Gejala atau kode error | Tindakan peserta | Bantuan atau alasan berhenti | Perbaikan | Hasil uji ulang |
|---|---:|---|---|---|---|---|---|
| — | — | — | — | — | — | — | — |

### Keputusan

- [ ] Delapan sesi lengkap. Minimal 7/8 peserta menghasilkan preview pertama yang benar secara mandiri dalam **kurang dari 300 detik**, minimal 3/4 di setiap jalur. Tepat 300 detik tidak lulus.
- [ ] Tidak ada input IP, port, token, atau allowlist manual. Satu persetujuan ix.print per sesi dan nol tambahan saat mengulang. Kedua hasil benar, tanpa job OS.
- [ ] Semua kegagalan dicatat dan jalur yang diperbaiki diuji ulang. Hentikan pengujian dan tahan rilis jika ada output tanpa izin, salah tujuan, atau duplikasi.

npm ____/4 · Script ____/4 · Total ____/8 · Keputusan ____ · Alasan ____

**Batas sesi ini** — hanya simulasi. Bukti installer dan perangkat fisik tetap terpisah di [matriks rilis](verification-matrix.md). Keberhasilan simulasi tidak membuktikan penerimaan spooler atau keluaran kertas.
