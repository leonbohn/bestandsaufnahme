# Bauwerksdoku – Projektplan

Web-App zur Annotation von Fotos für die Ist-Zustands-Dokumentation eines Bauwerks.
Ersetzt den bisherigen Workflow (DOCX mit eingefügten Bildern und Zeichenobjekten).

## 1. Ziel & Rahmen

- **Nutzer:** ein Architekt (Windows, Browser), arbeitet im Büro, überträgt handschriftliche Notizen.
- **Umfang:** ~20 Räume, mehrere hundert Fotos, Originale à 5–10 MB.
- **Struktur:** Raum → Fläche (`W1`–`W4` im Uhrzeigersinn, `D` = Decke, `B` = Boden) → eine oder mehrere Übersichten + n Detailbilder.
- **Annotation:**
  - Übersicht: nummerierte Pfeile (1, 2, 3 …), jeder verweist auf ein Detailbild.
  - Detailbild: nummerierte Pfeile (3.1, 3.2 …) mit Beschreibungstext.
- **Später:** gebündelter Export nach Typst → PDF.
- **Kein** Word-Export.
- **Betrieb:** axum-Server als NixOS-Modul auf dem VPS, hinter nginx mit TLS. Login über kanidm (OIDC) via oauth2-proxy, Zugriff nur für die Gruppe `bestandsaufnahme.users`.

## 2. Architektur

```
Browser (Vanilla JS, SVG-Overlay)
   │  HTTPS + Basic Auth
nginx (ACME, oauth2-proxy auth_request, client_max_body_size)
   │  http://127.0.0.1:<port>
axum-Server
   ├── Dateisystem = Datenbank (Originale + room.json)
   ├── Bild-Cache (Thumbnails, Previews, Export-Fassungen)
   └── (später) typst compile → PDF
```

Keine Datenbank. Die Ordnerstruktur ist die Quelle der Wahrheit für Bilder, `room.json` für Annotationen.

## 3. Datenverzeichnis

```
$DATA_DIR/
├── originals/                    # unverändert, nie überschreiben
│   └── R01_Flur/
│       ├── W1/  IMG_4711.jpg …
│       ├── W2/ … W4/
│       ├── D/
│       └── B/
├── rooms/
│   └── R01_Flur.json             # Annotationen pro Raum
├── backups/
│   └── R01_Flur/2026-12-11T15-04-00Z.json   # letzte N Versionen
├── cache/
│   ├── thumb/<key>.jpg           # ~400 px
│   ├── preview/<key>.jpg         # ~2000 px, Arbeitsansicht
│   └── export/<key>.jpg          # konfigurierbar, s. §7
└── exports/                      # erzeugte PDFs
```

- Raum-ID = Ordnername (`R01_Flur`). Die führende Nummer bestimmt die Reihenfolge.
- Welches Bild die Übersicht ist, wird **in der UI gewählt** und in der JSON gespeichert, nicht über Dateinamen kodiert.

## 4. Datenmodell (`rooms/<id>.json`)

```json
{
  "schema": 3,
  "revision": 17,
  "name": "Flur",
  "floor": "EG",
  "note": "",
  "surfaces": {
    "W1": {
      "overviews": [
        {
          "file": "IMG_4700.jpg",
          "arrows": [
            { "id": "a7f3", "from": [0.21, 0.40], "to": [0.35, 0.52], "details": ["IMG_4711.jpg"], "label": "" }
          ]
        }
      ],
      "details": {
        "IMG_4711.jpg": {
          "arrows": [
            { "id": "b19c", "from": [0.50, 0.10], "to": [0.62, 0.30], "label": "Setzriss im Putz, ca. 40 cm" }
          ],
          "note": ""
        }
      }
    }
  }
}
```

Regeln:

- **Koordinaten** relativ (0–1) zum **orientierungskorrigierten** Bild (siehe §5). `from` = Pfeilende (dort sitzt die Nummer), `to` = Spitze.
- **IDs sind stabil** (kurze zufällige IDs). **Anzeigenummern werden immer abgeleitet**, nie gespeichert:
  - Übersichtspfeil-Nr. = Position in `overviews[].arrows` (1-basiert), **fortlaufend über alle Übersichten der Fläche** in Reihenfolge von `overviews`.
  - Detailbild-Nr. = Nr. des ersten Übersichtspfeils, der darauf verweist; hat der Pfeil mehrere Details (beliebig viele, auch keins), dann mit Buchstabe (`3a`, `3b`, Reihenfolge der Auswahl).
  - Der Text an Detailpfeilen ist optional (ohne Text: im PDF nur der Pfeil).
  - Detailpfeil-Nr. = `<Detail-Nr>.<Position>`.
  - Wird ein Pfeil gelöscht oder umsortiert, nummeriert sich alles konsistent neu.
- **Reihenfolge** der Details im Report = Reihenfolge der Übersichtspfeile.
- `surfaces.<Fläche>.missing: true` markiert eine nicht vorhandene Wand (offene Raumzone ohne Trennwand). Sie braucht keine Übersicht, die Validierung meldet sie nicht, im PDF steht `missing_text` (frei bearbeitbar; leer = Standard „Keine Wand vorhanden (offene Raumzone)“, bei Decke/Boden „Keine Decke vorhanden“ / „Kein Boden vorhanden“).
- Der Raum mit dem Namen „Keller“ (`R07_Keller`; der Server setzt `photos_only`): keine Wände/Decke/Boden, nur der Ordner `F` („Fotos“). Alle Fotos kommen nummeriert ins PDF, Pfeile und Texte sind optional.
- `surfaces.<Fläche>.no_overview: true` (Übersicht nicht nötig, z. B. Unterzug an der Grenze zu einem anderen Raum): Details ohne Übersichtspfeil werden nach den Pfeilnummern fortlaufend nummeriert (Dateinamen-Reihenfolge) und kommen ins PDF.
- `surfaces.<Fläche>.disabled: true` lässt die Fläche ganz aus (PDF, Prüfung, Zählung); `note` an Raum, Fläche und Detail landet im PDF.
- `surfaces.<Fläche>.poor: [Dateiname, …]` markiert minderwertige Fotos (Übersicht oder Detail); sie stehen in den offenen Punkten, bis sie ersetzt sind. Ersetzen (`POST …/photos/{surface}/{file}/replace`): das neue Foto übernimmt Pfeile und Texte, das alte kommt nach `trash/`, die Markierung entfällt.
- Nach dem Ersetzen eines Fotos sind seine Pfeile `stale: true`: Nummer und Text bleiben, die Position gilt als ungültig. Sie werden in der UI nicht gezeichnet und müssen der Reihe nach neu gesetzt werden (erst dann sind neue Pfeile möglich); bis dahin stehen sie in den offenen Punkten, im PDF fehlen sie im Bild und die Legende vermerkt „Position noch offen“.
- `axes: {num: [1, 2], letter: ["A", "C"]}` am Raum: begrenzende Gebäudeachsen (senkrecht 1, 2, 3 …, waagerecht A, B, C …), geschrieben „1-2 x A-C“; jede der beiden Angaben ist optional. Die vorhandenen Achsen (`numbers`, `letters`) stehen gebäudeweit in `$DATA_DIR/config.json` und werden auf der Startseite eingestellt (`GET`/`PUT /api/config`).
- `surfaces.<Fläche>.order: [Dateiname, …]` ist die gewünschte Reihenfolge der Fotos links (Übersichten stehen immer oben, in ihrer Nummernreihenfolge); sie bestimmt auch die Nummern freier Details bei „Übersicht nicht nötig“.
- Schema 1 (einzelnes `overview`) wird beim Laden/Speichern automatisch nach `overviews` migriert.
- `revision` wird bei jedem Speichern erhöht und dient als Optimistic Lock (§6).
- Die Begleitdatei verweist auf Dateinamen. Fehlende oder umbenannte Dateien meldet die Validierung (§6), sie werden nicht stillschweigend ignoriert.

Zu entscheiden (siehe §10): Darf ein Übersichtspfeil ohne Detail existieren (dann mit `label`)? Darf ein Detailbild von mehreren Pfeilen referenziert werden?

## 5. Bilder & Cache

- **Orientierung:** EXIF-Orientation beim Erzeugen *jeder* abgeleiteten Fassung in die Pixel übernehmen (`image` 0.25: `ImageDecoder::orientation()` + `DynamicImage::apply_orientation`). Browser und Typst sehen dann identisch ausgerichtete Bilder, und die relativen Koordinaten stimmen überall.
- **Cache-Key:** `blake3(relativer Pfad, Dateigröße, mtime, Variante, Zielgröße)`. Ändert sich das Original, entsteht automatisch ein neuer Key.
- **Erzeugung:**
  - Beim Start einen Hintergrund-Scan aller Originale starten, Thumbs und Previews erzeugen.
  - Zusätzlich on-demand beim ersten Request, falls noch nicht vorhanden.
  - Dekodieren und Skalieren in `spawn_blocking`, Parallelität per `Semaphore` auf ~Anzahl CPUs begrenzen.
  - Gleichzeitige Requests auf dasselbe Bild nur einmal erzeugen (Map von in-flight Keys).
- **Varianten:** `thumb` (400 px lange Kante), `preview` (2000 px), `export` (siehe §7). JPEG mit Qualität ~85 (thumb/preview) bzw. ~92 (export).
- **Auslieferung:** `Cache-Control: public, max-age=31536000, immutable`. Die URL enthält den Key, sodass sich der Cache selbst invalidiert.
- **Formate:** Vorher klären, ob HEIC dabei ist (iPhone). Das `image`-Crate kann es nicht dekodieren. In dem Fall beim Upload konvertieren (libheif) oder auf der Kamera JPEG einstellen.
Es ist kein HEIC dabei. Entweder mit Digitalkamera oder mit Pixel 9 Pro aufgenommen.

## 6. Backend (axum)

### Crates

`axum`, `tokio`, `tower-http` (trace, compression), `serde`/`serde_json`, `image`, `blake3`, `rust-embed` (Frontend ins Binary), `tracing`/`tracing-subscriber`, `anyhow`/`thiserror`, `clap` (Config über CLI/Env), optional `fast_image_resize`.

### Routen

| Methode | Pfad | Zweck |
|---|---|---|
| GET | `/` , `/assets/*` | eingebettetes Frontend |
| GET | `/api/rooms` | Liste aller Räume (aus `originals/`), mit Fortschritt (annotierte Flächen) |
| GET | `/api/rooms/{room}` | `room.json` + Bildliste pro Fläche (Dateiname, Cache-Keys, Breite/Höhe der orientierten Fassung) |
| PUT | `/api/rooms/{room}` | speichern; Header `If-Match: <revision>` → bei Abweichung `409 Conflict` |
| POST | `/api/rooms/{room}/upload` | Multipart-Upload, Feldname = relativer Pfad `W1/IMG_….jpg` |
| GET | `/img/{variant}/{key}.jpg` | gecachtes Bild |
| GET | `/api/validate` | fehlende Dateien, Details ohne Übersichtspfeil, Pfeile ohne Text, Flächen ohne Übersicht |
| POST | `/api/export` | (später) Export-Job starten → Job-ID |
| GET | `/api/export/{job}` | Status / Download |

### Wichtige Details

- **Atomares Speichern:**
  1. Revision prüfen.
  2. Altversion nach `backups/` kopieren (letzte N=50 behalten).
  3. In `*.tmp` schreiben, `fsync`, `rename`.
  4. Pro Raum ein `Mutex`, damit Schreibvorgänge serialisiert werden.
- **Upload:**
  - axums `DefaultBodyLimit` (2 MB) auf der Upload-Route deaktivieren bzw. hochsetzen.
  - Felder per `field.chunk()` streamend auf die Platte schreiben, nicht in den RAM puffern.
  - Erst in eine Temp-Datei, dann `rename`. Existierende Originale nie überschreiben, bei Konflikt `409`.
- **Pfad-Sicherheit:** Raum, Fläche und Dateiname gegen eine Whitelist prüfen (Flächen: `W1`–`W4`, `D`, `B`; Dateinamen ohne `/`, `..`, Steuerzeichen). Endpunkte nehmen niemals beliebige Pfade an.
- **Bind:** nur `127.0.0.1`. Auth macht nginx.
- **Config** über Env/CLI: `DATA_DIR`, `LISTEN`, `PREVIEW_MAX_EDGE`, `EXPORT_MAX_EDGE`.

## 7. Export (Phase 2)

**Stand:** einfache Version läuft (`POST /api/export` mit `{rooms: []}` = alle, Status `GET /api/export/{job}`, Download `…/file`; Template `typst/report.typ`, eingebettete Typst-Fonts, kein Seitenverweis in der Legende, keine eigenen Fonts).

- Das Backend erzeugt `report.json` (Räume in Reihenfolge, Flächen, Bildpfade der Export-Fassungen inkl. Breite/Höhe, Pfeile mit **abgeleiteten** Nummern, Texte) und ruft `typst compile` mit festem Template auf (`typst/report.typ`, liest per `json()`).
- **Layout:**
  - Pro Raum eine Überschrift.
  - Pro Fläche: Übersichtsseite (Bild, Pfeile, Legende „3 → Detail 3, S. 12“), danach je Detail eine Seite (Bild, Pfeile, Legende „3.1 – Setzriss …“).
  - Pfeile per `place()` über dem Bild: relative Koordinaten × gesetzte Bildbreite bzw. -höhe. Zeichnen mit `line` + `polygon` für die Spitze oder mit dem Paket `cetz`.
  - Nummern-Badge am Pfeilende mit weißem Hintergrund, damit es auf jedem Foto lesbar bleibt.
- **Auflösung:** `EXPORT_MAX_EDGE` konfigurierbar, Standard 3000 px (≈ 300 ppi bei 25 cm, mehr kann der Druck nicht darstellen), optional `original`.
  - Typst rechnet Bilder nicht herunter. Mit Originalen wird das PDF mehrere GB groß, mit 3000 px grob 1–1,5 MB pro Bild.
  - Für die Beweissicherung die **Originale separat archivieren** und im PDF den Original-Dateinamen pro Abbildung angeben.
- **Fonts:** Fonts im Repo mitliefern und mit `--font-path` übergeben. Systemfonts auf NixOS nicht voraussetzen.
- **Job:** Der Export läuft als Hintergrund-Task, die UI fragt den Status ab. nginx-`proxy_read_timeout` ist dann unkritisch.

## 8. Frontend

- **Kein Build-Step:** Vanilla JS (ES-Module) + CSS, per `rust-embed` ins Binary. Später optional TypeScript.
- **Ansichten:**
  1. **Raumliste**: Fortschritt pro Raum (Flächen mit Übersicht / Pfeile ohne Text).
  2. **Raumansicht**: Tabs `W1 W2 W3 W4 D B`; links die Thumbnail-Leiste aller Bilder der Fläche, Mitte der Editor, rechts die Pfeil-/Legendenliste.
  3. **Editor** (für Übersicht und Detail gleich): `<img>` (Preview) + darübergelegtes `<svg viewBox="0 0 w h">`, Pfeilspitzen per `<marker>`, Nummern als `<text>` mit Hintergrund.
- **Interaktion** (für schnelle Dateneingabe aus Notizen optimiert):
  - Pfeil zeichnen: Maus drücken = Ende, loslassen = Spitze → Textfeld in der Seitenleiste bekommt sofort den Fokus → Enter → bereit für den nächsten Pfeil.
  - Anklicken markiert einen Pfeil, Endpunkte lassen sich ziehen, `Entf` löscht.
  - Reihenfolge in der Seitenleiste per Drag & Drop (bestimmt die Nummern).
  - Übersicht: Pfeil markieren → Thumbnail anklicken = Detail zuordnen. Nicht zugeordnete Bilder grau, zugeordnete mit Nummer markiert.
  - „Als Übersicht setzen“ per Kontextaktion am Thumbnail.
  - Tastatur: `←`/`→` nächstes/vorheriges Bild, `1`–`6` Fläche wechseln, `Esc` Auswahl aufheben.
  - Optional später: Zoom/Pan für präzises Setzen.
- **Mobil:** Responsives Layout (Foto oben, Steuerung darunter). Der Kamera-Knopf öffnet eine Live-Kamera (`getUserMedia` + `ImageCapture`), jede Aufnahme wird sofort in die gewählte Fläche hochgeladen, mehrere Fotos hintereinander möglich. Braucht HTTPS.
- **Speichern:** Autosave mit Debounce (~1 s) plus Statusanzeige („gespeichert“ / „speichert…“ / „Konflikt“). Bei `409` Hinweis anzeigen und neu laden, nichts überschreiben.
- **Upload:** Räume werden per Knopf angelegt, Fotos pro Fläche per Drag & Drop (auf Tab oder Bildbereich), Dateiauswahl oder Kamera hochgeladen. Der Upload eines kompletten Raumordners entfällt (Server-Route bleibt).
- **Autovervollständigung:** Beim Schreiben von Pfeiltexten schlägt die App satzweise Texte aus allen bisherigen Pfeilbeschriftungen vor (`GET /api/labels`, Tab = übernehmen, ↑/↓ + Enter = wählen).

## 9. Nix

- **Flake-Outputs:**
  - `packages.<system>.default`: Rust-Build (crane oder `rustPlatform.buildRustPackage`).
  - `devShells.<system>.default`: rustc, cargo, clippy, rust-analyzer, typst.
  - `nixosModules.default`.
- **Modul-Optionen:** `enable`, `package`, `dataDir` (Default `/var/lib/bauwerksdoku`), `listenAddress`, `port`, `previewMaxEdge`, `exportMaxEdge`, `virtualHost` (Domain).
- **systemd-Service:**
  - `DynamicUser=true`, `StateDirectory=bauwerksdoku`.
  - Härtung: `ProtectSystem=strict`, `ProtectHome=true`, `PrivateTmp=true`, `NoNewPrivileges=true`, `RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX`, `MemoryDenyWriteExecute=true`, `SystemCallFilter=@system-service`.
  - `typst` in `path` des Service (Phase 2).
- **nginx:**
  - `enableACME`, `forceSSL`.
  - Auth: `services.oauth2-proxy` mit kanidm als OIDC-Provider (PKCE S256), Client-Secret und Cookie-Secret aus sops (nicht im Store). Alternativ `basicAuthFile` (Pfad aus sops, nie `basicAuth = {…}`).
  - `client_max_body_size 2G;` für Uploads.
  - Proxy auf `127.0.0.1:<port>`.
- **Backup:** `services.restic.backups` für `dataDir`, mindestens `originals/` und `rooms/`; `cache/` ausschließen. Wichtig: Danach liegen die Originale nur noch auf dem VPS.

## 10. Offene Fragen (vor M4 klären)

1. Kamera/Format: JPEG oder HEIC?
2. Gibt es Übersichtspfeile ohne Detailbild bzw. Detailbilder, die von mehreren Pfeilen referenziert werden? (Teilweise geklärt: Flächen können mehrere Übersichten haben, Nummerierung läuft durch.)
3. Gibt es Bilder, die zu keiner Fläche passen (Ecken, Fenster, Installationen)? Eventuell eine zusätzliche Fläche `X`/„Sonstiges“.
4. Brauchen Räume Metadaten über Name und Geschoss hinaus (Raumnummer laut Plan, Fläche, Nutzung)?
5. Textbausteine für häufige Befunde („Setzriss“, „Feuchtefleck“, „Abplatzung“) als Autovervollständigung? Das spart bei hunderten Einträgen viel Tipparbeit.
6. Abbildungsnummerierung im PDF: global (Abb. 1–n) oder hierarchisch (R01-W1-3.2)?
7. Wie kommen die Bilder auf den Server: Web-Upload (geplant) oder zusätzlich SFTP/Syncthing?

## 11. Meilensteine

| # | Inhalt | Fertig, wenn |
|---|---|---|
| M0 | Flake, axum-Hello-World, NixOS-Modul, nginx + Basic Auth + ACME | Seite ist mit Passwort über HTTPS auf dem VPS erreichbar |
| M1 | Datenmodell (serde), Raumliste aus `originals/`, Laden/Speichern mit Revision, atomarem Write, Backups | Unit-Tests für Nummernableitung, Konflikt, atomares Schreiben |
| M2 | Bild-Cache inkl. Orientierung, Hintergrund-Scan, `/img`-Route | Hochkant-Handyfoto wird korrekt gedreht angezeigt |
| M3 | Ordner-Upload | Raumordner mit Unterordnern wird hochgeladen, Previews entstehen |
| M4 | Editor Übersicht: Pfeile zeichnen, verschieben, löschen, sortieren, Autosave | Pfeile überleben Reload |
| M5 | Details: Zuordnung Übersichtspfeil → Detail, Detailpfeile mit Text, abgeleitete Nummern | Ein Raum lässt sich vollständig annotieren |
| M6 | Tastaturbedienung, Validierung, Fortschrittsanzeige | Architekt testet mit den 2 bereits notierten Räumen |
| M7 | Typst-Template + Export-Job | PDF für einen Raum korrekt, Pfeile sitzen exakt |

**Früh deployen (M0):** Der Architekt sollte ab M4 testen. Erfahrungsgemäß ändert sich die Bedienung nach dem ersten echten Nutzertest am stärksten.

## 12. Konventionen für die Entwicklung

- Rust Edition 2024, `cargo clippy -- -D warnings`, `cargo fmt`.
- Code und JSON-Felder auf Englisch, UI-Texte auf Deutsch.
- Domänenlogik (Nummerierung, Validierung, Pfadprüfung) in einem eigenen Modul ohne axum-Abhängigkeit, mit Unit-Tests.
- Frontend ohne Abhängigkeiten.
- Originale werden vom Code nie überschrieben und nie endgültig gelöscht. Verschieben (zwischen Flächen) und Löschen (Foto oder Raum) gehen über `trash/<Zeit>/…` bzw. einen Rename ohne Überschreiben; den Papierkorb leert nur ein Mensch auf dem Server. Der Server verschiebt dabei die Annotationen mit (`POST …/move`, `DELETE …/photos/{surface}/{file}`, `DELETE …/rooms/{room}`).
