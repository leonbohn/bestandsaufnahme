// Bestandsaufnahme report. Reads report.json (written by the server, numbers already derived).
#let data = json("report.json")
#let red = rgb("#d00000")

#set document(title: data.title)
#set page(
  paper: "a4",
  margin: (x: 15mm, top: 18mm, bottom: 18mm),
  footer: context [
    #set text(8pt, fill: gray)
    #data.title #h(1fr) #counter(page).display()
  ],
)
#set text(font: "Libertinus Serif", lang: "de", size: 10.5pt)
#show heading.where(level: 1): set text(18pt)
#show heading.where(level: 2): set text(14pt)

// Photo with numbered arrows on top. Arrow coordinates are relative (0..1) to the photo,
// `from` carries the number badge, `to` is the tip.
#let annotated(img, arrows, max-w, max-h) = {
  let aspect = img.w / img.h
  let w = calc.min(max-w, max-h * aspect)
  let h = w / aspect
  box(width: w, height: h, clip: true, {
    image(img.image, width: w, height: h)
    // arrows of a replaced photo whose position is not set yet are not drawn
    for a in arrows.filter(a => not a.stale) {
      let x1 = a.from.at(0) * w
      let y1 = a.from.at(1) * h
      let x2 = a.to.at(0) * w
      let y2 = a.to.at(1) * h
      let dx = (x2 - x1) / 1pt
      let dy = (y2 - y1) / 1pt
      let len = calc.max(calc.sqrt(dx * dx + dy * dy), 0.001)
      let (ux, uy) = (dx / len, dy / len)
      let (head, half, r) = (9pt, 3.5pt, 7pt)
      let (bx, by) = (x2 - ux * head, y2 - uy * head)
      place(top + left, line(start: (x1, y1), end: (bx, by), stroke: (paint: red, thickness: 1.5pt)))
      place(top + left, polygon(fill: red, (x2, y2), (bx - uy * half, by + ux * half), (bx + uy * half, by - ux * half)))
      place(top + left, dx: x1 - r, dy: y1 - r, circle(
        radius: r, fill: white, stroke: (paint: red, thickness: 1pt), inset: 0pt,
        align(center + horizon, text(size: 8pt, weight: "bold", fill: black, a.no)),
      ))
    }
  })
}

#show link: set text(fill: rgb("#0b5cad"))

#let page-of(id) = context counter(page).at(label(id)).first()

// "-> Detail 3 (S. 12)", a link to the detail page when there is one
#let target(a) = if a.target_id != none {
  link(label(a.target_id))[→ #a.target (S. #page-of(a.target_id))]
} else if a.target != "" [→ #a.target]

// Texts may contain line breaks (shift+enter in the app)
#let multi(t) = t.split("\n").join(linebreak())

// Free-text comment of a room or surface
#let note-box(t) = block(width: 100%, fill: luma(242), inset: 8pt, radius: 3pt, multi(t))

#let legend(rows) = grid(
  columns: (auto, 1fr), row-gutter: 5pt, column-gutter: 10pt,
  ..rows.map(r => (strong(r.at(0)), r.at(1))).flatten(),
)

// Title page
#page(footer: none)[
  #align(center + horizon)[
    #text(28pt, weight: "bold")[#data.title]
    #v(6mm)
    #text(14pt)[#data.subtitle]
    #v(2mm)
    #text(11pt, fill: gray)[#datetime.today().display("[day].[month].[year]")]
  ]
]
#outline(depth: 2, title: [Inhalt])

#for room in data.rooms [
  #pagebreak(weak: true)
  #heading(level: 1)[#room.id #sym.dash.en #room.name#if room.floor != "" [ (#room.floor)]#if room.axes != "" [ · #room.axes]]
  #if room.note != "" [#note-box(room.note)]

  #for s in room.surfaces [
    #pagebreak(weak: true)
    #heading(level: 2)[#s.title]
    #if s.note != "" [#note-box(s.note) #v(2mm)]
    #if s.missing [
      Keine Wand vorhanden (offene Raumzone).
    ] else if s.overviews.len() == 0 and s.details.len() == 0 [
      Noch nicht dokumentiert.
    ]

    #for (i, o) in s.overviews.enumerate() [
      #if i > 0 [#pagebreak()]
      *Übersicht#if s.overviews.len() > 1 [ #(i + 1)]* #h(1em) #text(size: 8pt, fill: gray)[#o.file]
      #v(2mm)
      #align(center, annotated(o, o.arrows, 180mm, 160mm))
      #v(3mm)
      #legend(o.arrows.map(a => (a.no, [#multi(a.text)#if a.stale [ #text(fill: red)[(Position noch offen)]]#if a.target != "" and a.text != "" [ – ]#target(a)])))
    ]

    #for d in s.details [
      #pagebreak()
      #block[*Detail #d.no* #h(1em) #text(size: 8pt, fill: gray)[#d.file]]#label(d.id)
      #v(2mm)
      #align(center, annotated(d, d.arrows, 180mm, 160mm))
      #v(3mm)
      #legend(d.arrows.map(a => (a.no, [#multi(a.text)#if a.stale [ #text(fill: red)[(Position noch offen)]]])))
      #if d.note != "" [#v(3mm) #note-box(d.note)]
    ]
  ]
]
