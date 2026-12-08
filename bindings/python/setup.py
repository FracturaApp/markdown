import shutil
from pathlib import Path

from setuptools import Distribution, setup
from setuptools.command.bdist_wheel import bdist_wheel
from setuptools.command.build_py import build_py

NATIVE_DIR = Path(__file__).resolve().parent.parent.parent / "packages" / "markdown" / "dist" / "native"
LIBRARY_NAMES = ("libfractura_markdown.so", "libfractura_markdown.dylib", "fractura_markdown.dll")


class BuildPy(build_py):
    """Copies the native library from packages/markdown/dist/native into the package."""

    def run(self):
        super().run()

        libraries = [NATIVE_DIR / name for name in LIBRARY_NAMES if (NATIVE_DIR / name).is_file()]

        if not libraries:
            raise RuntimeError(
                f"No native library in {NATIVE_DIR}; build it with `bun run build` first"
            )

        for library in libraries:
            shutil.copy2(library, Path(self.build_lib) / "fractura_markdown" / library.name)


class NativeDistribution(Distribution):
    def has_ext_modules(self):
        return True


class BdistWheel(bdist_wheel):
    """Tags the wheel for the platform its native library was built for, not a Python ABI."""

    def get_tag(self):
        _, _, platform = super().get_tag()
        return "py3", "none", platform


setup(distclass=NativeDistribution, cmdclass={"build_py": BuildPy, "bdist_wheel": BdistWheel})
