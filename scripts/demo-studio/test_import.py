"""python3 -m unittest scripts/demo-studio/test_import.py"""
import importlib.util, os, tempfile, unittest
from PIL import Image

spec = importlib.util.spec_from_file_location("imp", os.path.join(os.path.dirname(__file__), "import.py"))
imp = importlib.util.module_from_spec(spec); spec.loader.exec_module(imp)


class ImportTest(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp()

    def photo(self, name, size, exif=False):
        p = os.path.join(self.d, name)
        im = Image.new("RGB", size, (90, 100, 130))
        kw = {}
        if exif:
            e = Image.Exif(); e[0x010F] = "SecretPhoneMaker"; kw["exif"] = e
        im.save(p, **kw)
        return p

    def files(self, **over):
        f = {n: self.photo(n + ".jpg", (4032, 3024), exif=True) for n in imp.NAMES}
        f.update(over)
        return f

    def test_four_photos_become_the_pack_pictures_without_hidden_data(self):
        out = os.path.join(self.d, "out")
        imp.run(self.files(), out)
        for n in imp.NAMES:
            im = Image.open(os.path.join(out, "cameras", n + ".jpg"))
            self.assertEqual(im.size, (1920, 1080))
            self.assertEqual(len(im.getexif()), 0)
        self.assertIn("own photographs", open(os.path.join(out, "SOURCES.md")).read())

    def test_a_3_2_photograph_is_centre_cropped(self):
        out = os.path.join(self.d, "out32")
        imp.run(self.files(wide=self.photo("w.jpg", (6000, 4000))), out)
        self.assertEqual(Image.open(os.path.join(out, "cameras", "wide.jpg")).size, (1920, 1080))

    def test_small_upright_and_odd_shapes_are_refused_and_nothing_is_written(self):
        for bad in ((1280, 720), (3024, 4032), (3000, 3000)):
            out = os.path.join(self.d, f"out{bad[0]}x{bad[1]}")
            with self.assertRaises(SystemExit):
                imp.run(self.files(desk=self.photo("bad.jpg", bad)), out)
            self.assertFalse(os.path.exists(os.path.join(out, "cameras")))


if __name__ == "__main__":
    unittest.main()
