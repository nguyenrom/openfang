"""Chat Contact — cross-channel contact profile."""

import json
import frappe
from frappe.model.document import Document


class ChatContact(Document):
    """A contact who can be reached across multiple channels.
    
    Maintains a mapping of channel → platform user IDs so the same
    person can be identified across Messenger, Zalo, WhatsApp, etc.
    """

    def get_platform_ids(self):
        """Return platform IDs as a dict."""
        if self.platform_ids_json:
            return json.loads(self.platform_ids_json)
        return {}

    def set_platform_id(self, channel, platform_id):
        """Add or update a platform ID for a channel."""
        ids = self.get_platform_ids()
        ids[channel] = platform_id
        self.platform_ids_json = json.dumps(ids)

    @staticmethod
    def find_or_create(tenant, channel, platform_id, display_name=""):
        """Find a contact by platform ID or create a new one.
        
        This is the main entry point for the sync worker when
        processing inbound messages from the gateway.
        """
        # Search existing contacts
        contacts = frappe.get_all(
            "Chat Contact",
            filters={"tenant": tenant},
            fields=["name", "platform_ids_json"],
        )

        for c in contacts:
            if c.platform_ids_json:
                ids = json.loads(c.platform_ids_json)
                if ids.get(channel) == platform_id:
                    return frappe.get_doc("Chat Contact", c.name)

        # Create new contact
        contact = frappe.get_doc({
            "doctype": "Chat Contact",
            "tenant": tenant,
            "display_name": display_name or f"{channel}:{platform_id[:8]}",
            "platform_ids_json": json.dumps({channel: platform_id}),
            "last_seen_at": frappe.utils.now(),
        })
        contact.insert(ignore_permissions=True)
        return contact
