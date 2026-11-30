package com.example.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
data class Task(
    val id: String,
    val title: String,
    val done: Boolean = false,
    @SerialName("created_at") val createdAt: String
)

/** The POST body. Separate from [Task] so a client cannot pick its own id. */
@Serializable
data class NewTask(val title: String, val done: Boolean = false)

/** The PATCH body: an absent field means "leave it alone". */
@Serializable
data class TaskPatch(val title: String? = null, val done: Boolean? = null)
