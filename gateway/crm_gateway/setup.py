from setuptools import setup, find_packages

setup(
    name="crm_gateway",
    version="0.1.0",
    description="CRM Message Gateway — Frappe integration for multi-tenant omni-channel chat",
    author="OpenFang",
    packages=find_packages(),
    zip_safe=False,
    include_package_data=True,
    install_requires=[
        "frappe",
        "pika>=1.3.0",  # RabbitMQ client
    ],
)
