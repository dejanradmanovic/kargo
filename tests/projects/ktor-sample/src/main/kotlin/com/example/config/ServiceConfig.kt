package com.example.config

import com.example.BuildConfig

/**
 * Everything the service needs to know about where and how it runs.
 *
 * `name` and `version` come from the manifest by way of the generated
 * `BuildConfig`, so they cannot drift from the jar they are compiled into. The
 * rest has a build-time default that the environment overrides, which is what
 * lets one jar run locally and in a container without a rebuild.
 */
data class ServiceConfig(
    val name: String,
    val version: String,
    val host: String,
    val port: Int,
    val environment: String
) {
    companion object {
        /** Port 0 asks the OS for a free one. The self-check runs on it. */
        const val EPHEMERAL_PORT: Int = 0

        fun fromEnvironment(env: (String) -> String? = System::getenv): ServiceConfig = ServiceConfig(
            name = BuildConfig.APPLICATION_NAME,
            version = BuildConfig.VERSION_NAME,
            host = env("HOST") ?: BuildConfig.DEFAULT_HOST,
            port = env("PORT")?.toIntOrNull() ?: BuildConfig.DEFAULT_PORT.toInt(),
            environment = env("APP_ENV") ?: BuildConfig.ENVIRONMENT
        )
    }
}
