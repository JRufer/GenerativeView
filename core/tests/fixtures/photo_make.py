#!/usr/bin/env python3
"""Make photo.jpg: a drawn landscape carrying what a camera and then a photo
editor write into a file. Needs Pillow and piexif. The camera is invented."""
import os, random, struct
from PIL import Image, ImageCms, ImageDraw, ImageFilter
import piexif
from piexif import ExifIFD as E, GPSIFD as G, ImageIFD as I

W, H = 960, 640
random.seed(4)
im = Image.new("RGB", (W, H))
d = ImageDraw.Draw(im)
for y in range(H):
    t = y / H
    d.line([(0, y), (W, y)], fill=(int(60 + 190 * t), int(90 + 90 * t), int(150 - 10 * t)))
d.ellipse([620, 220, 700, 300], fill=(255, 236, 190))
for base, rough, color in [(360, 70, (96, 84, 120)), (430, 50, (62, 60, 92)), (510, 30, (30, 36, 56))]:
    pts, y = [(0, H)], base
    for x in range(0, W + 40, 40):
        y = min(base + rough, max(base - rough, y + random.randint(-rough // 2, rough // 2)))
        pts.append((x, y))
    d.polygon(pts + [(W, H)], fill=color)
im = im.filter(ImageFilter.GaussianBlur(0.7))

zeroth = {
    I.Make: "Halden", I.Model: "Halden M50", I.Orientation: 1, I.Software: "Halden M50 Ver.1.20",
    I.XResolution: (300, 1), I.YResolution: (300, 1), I.ResolutionUnit: 2,
    I.DateTime: "2026:05:04 09:12:40", I.Artist: "Sam Field", I.Copyright: "Sam Field 2026",
}
camera = {
    E.ExposureTime: (1, 250), E.FNumber: (28, 10), E.ISOSpeedRatings: 400, E.ExposureProgram: 3,
    E.DateTimeOriginal: "2026:05:03 19:42:07", E.DateTimeDigitized: "2026:05:03 19:42:07",
    E.OffsetTimeOriginal: "+02:00", E.SubSecTimeOriginal: "37",
    E.ExposureBiasValue: (-1, 3), E.MaxApertureValue: (297, 100), E.MeteringMode: 5, E.Flash: 16,
    E.FocalLength: (50, 1), E.FocalLengthIn35mmFilm: 75, E.ColorSpace: 1, E.WhiteBalance: 0,
    E.ExposureMode: 0, E.SceneCaptureType: 0, E.LensModel: "Halden 24-70mm F2.8 S",
    E.LensSpecification: ((24, 1), (70, 1), (28, 10), (28, 10)), E.BodySerialNumber: "0412345",
    E.MakerNote: bytes(range(200)),
}
gps = {
    G.GPSLatitudeRef: "S", G.GPSLatitude: ((45, 1), (1, 1), (5238, 100)),
    G.GPSLongitudeRef: "E", G.GPSLongitude: ((168, 1), (39, 1), (4512, 100)),
    G.GPSAltitudeRef: 0, G.GPSAltitude: (3105, 10), G.GPSImgDirectionRef: "T", G.GPSImgDirection: (2925, 10),
}
exif = piexif.dump({"0th": zeroth, "Exif": camera, "GPS": gps})

xmp = """<?xpacket begin='\ufeff' id='W5M0MpCehiHzreSzNTczkc9d'?>
<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>
<rdf:Description rdf:about='' xmlns:xmp='http://ns.adobe.com/xap/1.0/' xmlns:dc='http://purl.org/dc/elements/1.1/'
 xmlns:xmpMM='http://ns.adobe.com/xap/1.0/mm/' xmlns:stEvt='http://ns.adobe.com/xap/1.0/sType/ResourceEvent#' xmp:Rating='4'>
<dc:title><rdf:Alt><rdf:li xml:lang='de'>Letztes Licht</rdf:li><rdf:li xml:lang='x-default'>Last light</rdf:li></rdf:Alt></dc:title>
<dc:subject><rdf:Bag><rdf:li>mountains</rdf:li><rdf:li>dusk</rdf:li></rdf:Bag></dc:subject>
<xmpMM:History><rdf:Seq><rdf:li stEvt:action='saved' stEvt:changed='/'/></rdf:Seq></xmpMM:History>
</rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end='w'?>""".encode()

def iptc(number, text):
    return b"\x1c\x02" + bytes([number]) + struct.pack(">H", len(text.encode())) + text.encode()
record = iptc(90, "Queenstown") + iptc(101, "New Zealand") + iptc(120, "The range from the lake road.")
resource = b"8BIM" + struct.pack(">H", 0x0404) + b"\0\0" + struct.pack(">I", len(record)) + record + b"\0" * (len(record) % 2)

def segment(marker, body):
    return bytes([0xFF, marker]) + struct.pack(">H", len(body) + 2) + body

out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "photo.jpg")
icc = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
im.save(out, quality=82, subsampling="4:2:0", exif=exif, icc_profile=icc)
data = open(out, "rb").read()
# After the EXIF segment, where editors put them.
at = data.index(b"\xff\xe1")
at += 2 + struct.unpack(">H", data[at + 2:at + 4])[0]
extra = segment(0xE1, b"http://ns.adobe.com/xap/1.0/\0" + xmp) + segment(0xED, b"Photoshop 3.0\0" + resource)
open(out, "wb").write(data[:at] + extra + data[at:])
