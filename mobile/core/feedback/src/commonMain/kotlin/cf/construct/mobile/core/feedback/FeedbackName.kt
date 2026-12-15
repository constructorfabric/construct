package cf.construct.mobile.core.feedback

import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.identityName

/** The name a feedback is sent under: the name of the identity in the linked profile, else [deviceName]. */
fun MemoryFacts?.feedbackName(deviceName: String): String = this?.identityName().orEmpty().ifEmpty { deviceName }
