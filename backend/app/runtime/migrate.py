"""Apply bundled Alembic migrations when the sidecar boots.

A fresh install has an empty data directory, so the schema has to be created
before any route touches the database. The migration scripts and ``alembic.ini``
ship inside the PyInstaller bundle (see ``backend/packaging/autojob-core.spec``),
which means the script location is resolved from the bundle root, not the cwd.
"""

from __future__ import annotations

from pathlib import Path

from alembic import command
from alembic.config import Config

from app.config import resource_root, settings


def run_migrations() -> bool:
    """Upgrade the database to the bundled head revision.

    Returns ``True`` when migrations ran, ``False`` when the bundled migration
    scripts are unavailable (e.g. a bare source checkout without ``alembic/``).
    """
    root: Path = resource_root()
    ini_path = root / "alembic.ini"
    scripts_dir = root / "alembic"
    if not ini_path.is_file() or not scripts_dir.is_dir():
        return False

    settings.ensure_directories()
    config = Config(str(ini_path))
    config.set_main_option("script_location", str(scripts_dir))
    config.set_main_option("sqlalchemy.url", settings.database_url)
    command.upgrade(config, "head")
    return True
