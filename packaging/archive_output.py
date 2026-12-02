"""Write release archives and their SHA-256 files in the destination filesystem."""

import hashlib
import os
import tempfile
from contextlib import ExitStack, contextmanager
from pathlib import Path


def stream_sha256(stream):
    digest = hashlib.sha256()
    while chunk := stream.read(1024 * 1024):
        digest.update(chunk)
    return digest.hexdigest()


def sha256(path):
    with path.open("rb") as stream:
        return stream_sha256(stream)


@contextmanager
def publication_lock(folder):
    # Two filenames change per archive. Serialize just those replacements.
    if os.name == "nt":
        import msvcrt

        flags = os.O_RDWR | os.O_CREAT | os.O_TEMPORARY
        with os.fdopen(os.open(folder / ".vpn-archive.lock", flags), "r+b") as lock:
            msvcrt.locking(lock.fileno(), msvcrt.LK_LOCK, 1)
            yield
    else:
        import fcntl

        fd = os.open(folder, os.O_RDONLY)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX)
            yield
        finally:
            os.close(fd)


@contextmanager
def staged_archive(target):
    """Keep the previous output available while the new archive is being built."""
    target.parent.mkdir(parents=True, exist_ok=True)
    checksum = target.with_name(target.name + ".sha256")
    with tempfile.TemporaryDirectory(dir=target.parent, prefix=".vpn-archive-") as tmp:
        work = Path(tmp)
        archive = work / "archive"
        yield archive

        new_checksum = work / "new-checksum"
        new_checksum.write_bytes(f"{sha256(archive)}  {target.name}\n".encode("utf-8"))
        with publication_lock(target.parent), ExitStack() as rollback:
            # The checksum marks a complete build. Withdraw it first and install it last.
            for path, backup in [(checksum, work / "old-checksum"), (target, work / "old-archive")]:
                if path.is_file():
                    path.replace(backup)
                    rollback.callback(backup.replace, path)
            archive.replace(target)
            rollback.callback(target.unlink)
            new_checksum.replace(checksum)
            rollback.pop_all()
