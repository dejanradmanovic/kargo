package com.example.koin

import org.koin.core.annotation.ComponentScan
import org.koin.core.annotation.Module
import org.koin.core.annotation.Single

@Module
@ComponentScan("com.example.koin")
class KoinModule

@Single
class Shouter {
    fun shout(message: String): String = "${message.uppercase()} (Koin via KSP)"
}
