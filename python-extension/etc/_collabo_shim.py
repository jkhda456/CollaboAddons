"""The python-extension add-on's packages in an environment that does not have them: a virtual
environment without the system's site-packages, or a build's isolated one.

pip installs them there from /usr/share/python-wheels as shims (tools/make-shims.py): wheels with a
package's .dist-info alone — its version, requirements and console scripts, so pip resolves and
lists it as any other — and a .pth that calls link(). The code is the system's own, read where it
is installed, and not copied: in the boot image as the engine serves it, read-only
(/run/collabo/images: userspace/rootfs/init.c), so that a pip that removes the system's copy from
site-packages (`pip install --force-reinstall numpy` outside a virtual environment, which puts the
shim in its place) leaves the package working; or site-packages, when the images were unpacked
into the guest's memory instead. The finder goes last on sys.meta_path: a package of the same name
that the environment has itself (pip install of a real wheel) is found before it.

This file is in the interpreter's own directory (/usr/lib/python3.13), on every environment's path.
"""
import importlib.machinery
import sys

SITE = "/usr/lib/python3.13/site-packages"
IMAGE = "/run/collabo/images" + SITE
PLACES = [IMAGE, SITE]


class Finder:
    """Finds `names`, top-level modules and packages only, where the system has them installed."""

    def __init__(self, distribution, names):
        self.distribution = distribution
        self.names = frozenset(names)

    def find_spec(self, name, path=None, target=None):
        if path is not None or name not in self.names:
            return None
        return importlib.machinery.PathFinder.find_spec(name, PLACES)

    def invalidate_caches(self):
        pass

    def __repr__(self):
        return f"<_collabo_shim.Finder {self.distribution} {sorted(self.names)}>"


def link(distribution, names):
    """What a shim's .pth calls: `names` (the distribution's top-level modules) from the system."""
    if not any(isinstance(f, Finder) and f.distribution == distribution for f in sys.meta_path):
        sys.meta_path.append(Finder(distribution, names))
