"""Chat Message — individual message record."""

from frappe.model.document import Document


class ChatMessage(Document):
    """An individual message within a conversation.
    
    Inbound messages are created by the gateway sync worker.
    Outbound messages are created when agents reply.
    """
    pass
