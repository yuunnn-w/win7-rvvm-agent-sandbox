from setuptools import Extension, setup
setup(name="agent_native", version="0.1.0", ext_modules=[Extension("agent_native", sources=["agent_native.c"])])
