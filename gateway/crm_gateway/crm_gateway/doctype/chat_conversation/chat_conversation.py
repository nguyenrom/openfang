"""Chat Conversation — tracks customer conversations across channels."""

import frappe
from frappe.model.document import Document


class ChatConversation(Document):
    """A conversation between a contact and the CRM via a channel account.
    
    Created automatically when the gateway receives a first message
    from a new contact on a channel account.
    """

    def before_save(self):
        if not self.title and self.contact:
            contact = frappe.get_doc("Chat Contact", self.contact)
            channel_account = frappe.get_doc("Channel Account", self.channel_account)
            self.title = f"{contact.display_name} via {channel_account.account_name}"

    @frappe.whitelist()
    def assign_to(self, agent):
        """Assign this conversation to a CRM agent."""
        self.assigned_agent = agent
        self.status = "Assigned"
        self.save()
        frappe.msgprint(f"Conversation assigned to {agent}")

    @frappe.whitelist()
    def resolve(self):
        """Mark conversation as resolved."""
        self.status = "Resolved"
        self.save()

    @frappe.whitelist()
    def reply(self, text):
        """Send a reply through the channel account."""
        if not self.contact:
            frappe.throw("No contact linked to this conversation")

        contact = frappe.get_doc("Chat Contact", self.contact)
        channel_account = frappe.get_doc("Channel Account", self.channel_account)

        # Determine the platform ID for this channel
        platform_ids = contact.get_platform_ids()
        channel_type = channel_account.channel_type
        recipient_id = platform_ids.get(channel_type)

        if not recipient_id:
            frappe.throw(f"Contact has no {channel_type} platform ID")

        # Send via gateway
        result = channel_account.send_message(recipient_id, text)

        # Create outbound message record
        frappe.get_doc({
            "doctype": "Chat Message",
            "conversation": self.name,
            "direction": "Outbound",
            "content_type": "Text",
            "content": text,
            "sender_type": "Agent",
            "sender_name": frappe.session.user,
        }).insert(ignore_permissions=True)

        self.last_message_at = frappe.utils.now()
        self.last_message_preview = text[:100]
        self.message_count = (self.message_count or 0) + 1
        self.save()

        return result
