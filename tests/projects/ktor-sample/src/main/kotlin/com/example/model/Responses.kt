package com.example.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** The body every 4xx and 5xx carries, so clients parse one shape. */
@Serializable
data class ErrorResponse(val error: String, val message: String)

@Serializable
data class HealthResponse(
    val status: String,
    val service: String,
    val version: String,
    val environment: String,
    @SerialName("uptime_ms") val uptimeMillis: Long
)
