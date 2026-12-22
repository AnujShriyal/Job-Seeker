import os
import sys

import pytest

# Ensure backend root is on sys.path
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

# Fresh checkouts and CI start with an empty data directory. Apply the bundled
# Alembic migrations before any test imports the engine/models and touches the
# database.
from app.runtime.migrate import run_migrations

run_migrations()

from app.db import SessionLocal, engine


@pytest.fixture(scope="session")
def db_engine():
    return engine


@pytest.fixture
def db_session():
    session = SessionLocal()
    try:
        yield session
    finally:
        session.rollback()
        session.close()
