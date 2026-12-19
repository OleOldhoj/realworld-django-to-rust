# Benchmark settings: the app's own settings plus persistent database connections,
# the usual production setting (Django's default opens a new connection per request).
from config.settings import *  # noqa: F401,F403

DATABASES["default"]["CONN_MAX_AGE"] = 60  # noqa: F405
