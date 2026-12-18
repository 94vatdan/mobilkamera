package no.mobilkamera

import java.io.BufferedOutputStream
import java.io.DataInputStream
import java.io.EOFException
import java.io.OutputStream
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.nio.ByteBuffer

/**
 * Protokollserver (port 27183) for PC-/Mac-appen. Se docs/protokoll.md.
 *
 * PC-en holder forbindelsen åpen hele tiden, men kameraet går bare
 * mellom START og STOP. En ny tilkobling erstatter en gammel.
 */
class ControlServer(
    private val port: Int,
    private val helloJson: () -> String,
    private val onStart: (address: String) -> Unit,
    private val onStop: () -> Unit,
    private val onKeyFrameRequest: () -> Unit,
) {
    companion object {
        const val HELLO: Byte = 0x01
        const val START: Byte = 0x02
        const val STOP: Byte = 0x03
        const val VIDEO: Byte = 0x04
        const val KEYFRAME: Byte = 0x06
        const val PING: Byte = 0x07

        const val FLAG_KEY = 0x01
        const val FLAG_CONFIG = 0x02

        const val HEADER_SIZE = 16
        const val MAX_PAYLOAD = 64 * 1024
    }

    private var serverSocket: ServerSocket? = null
    @Volatile private var client: Socket? = null
    @Volatile private var out: OutputStream? = null
    @Volatile private var streaming = false
    @Volatile private var running = false
    private val writeLock = Any()

    fun start() {
        running = true
        Thread({ acceptLoop() }, "mobilkamera-control").apply { isDaemon = true }.start()
    }

    private fun acceptLoop() {
        try {
            val server = ServerSocket().apply {
                reuseAddress = true
                bind(InetSocketAddress(port))
            }
            serverSocket = server
            while (running) {
                val socket = server.accept()
                client?.let { dropClient(it) } // ny PC-tilkobling erstatter den gamle
                socket.tcpNoDelay = true
                socket.sendBufferSize = 512 * 1024
                socket.keepAlive = true
                client = socket
                out = BufferedOutputStream(socket.getOutputStream(), 256 * 1024)
                send(HELLO, 0, 0, helloJson().toByteArray(Charsets.UTF_8))
                Thread({ readLoop(socket) }, "mobilkamera-control-reader").apply { isDaemon = true }.start()
            }
        } catch (_: Exception) {
            // Serveren ble stoppet.
        }
    }

    private fun readLoop(socket: Socket) {
        try {
            val input = DataInputStream(socket.getInputStream().buffered())
            val header = ByteArray(HEADER_SIZE)
            while (true) {
                input.readFully(header)
                val bb = ByteBuffer.wrap(header)
                val type = bb.get()
                bb.get() // flagg
                bb.short // reservert
                val length = bb.int
                bb.long // pts
                if (length < 0 || length > MAX_PAYLOAD) throw IllegalStateException("for stor melding")
                val payload = ByteArray(length)
                input.readFully(payload)
                handle(socket, type, payload)
            }
        } catch (_: EOFException) {
        } catch (_: Exception) {
        }
        dropClient(socket)
    }

    private fun handle(socket: Socket, type: Byte, payload: ByteArray) {
        when (type) {
            START -> if (!streaming) {
                streaming = true
                onStart(socket.inetAddress.hostAddress ?: "?")
            } else {
                onKeyFrameRequest()
            }
            STOP -> if (streaming) {
                streaming = false
                onStop()
            }
            KEYFRAME -> onKeyFrameRequest()
            PING -> send(PING, 0, 0, payload)
            else -> Unit // ukjente meldinger ignoreres (nyere PC-app)
        }
    }

    val isStreaming: Boolean get() = streaming && client != null

    /** Sender ett videobilde. Kalles fra koderens tråd. */
    fun sendVideo(data: ByteArray, isConfig: Boolean, isKey: Boolean, ptsUs: Long) {
        if (!streaming) return
        var flags = 0
        if (isKey) flags = flags or FLAG_KEY
        if (isConfig) flags = flags or FLAG_CONFIG
        send(VIDEO, flags, ptsUs, data)
    }

    private fun send(type: Byte, flags: Int, ptsUs: Long, payload: ByteArray) {
        val o = out ?: return
        val socket = client ?: return
        val header = ByteBuffer.allocate(HEADER_SIZE)
            .put(type).put(flags.toByte()).putShort(0).putInt(payload.size).putLong(ptsUs)
            .array()
        try {
            synchronized(writeLock) {
                o.write(header)
                o.write(payload)
                o.flush()
            }
        } catch (_: Exception) {
            dropClient(socket)
        }
    }

    @Synchronized
    private fun dropClient(socket: Socket) {
        if (client !== socket) return
        client = null
        out = null
        try { socket.close() } catch (_: Exception) {}
        if (streaming) {
            streaming = false
            onStop()
        }
    }

    fun stop() {
        running = false
        client?.let { dropClient(it) }
        try { serverSocket?.close() } catch (_: Exception) {}
    }
}
