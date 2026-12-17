using namespace System.Security.Cryptography
using namespace System.Security.Cryptography.X509Certificates

# Embedded, fixed script. The host supplies only paths. No secret is passed on
# the command line, placed in the environment or added to a certificate store.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.Security
$key = $env:RSI_LOCAL_KEY_PATH
$scope = [DataProtectionScope]::CurrentUser

if (![IO.File]::Exists($key)) {
    $rsa = [RSA]::Create(3072)
    try {
        $request = [CertificateRequest]::new(
            'CN=RS Installer Development', $rsa, [HashAlgorithmName]::SHA256, [RSASignaturePadding]::Pkcs1)
        $request.CertificateExtensions.Add([X509BasicConstraintsExtension]::new($false, $false, 0, $true))
        $request.CertificateExtensions.Add([X509KeyUsageExtension]::new([X509KeyUsageFlags]::DigitalSignature, $true))
        $usage = [OidCollection]::new()
        [void]$usage.Add([Oid]::new('1.3.6.1.5.5.7.3.3'))
        $request.CertificateExtensions.Add([X509EnhancedKeyUsageExtension]::new($usage, $true))
        $now = [DateTimeOffset]::UtcNow
        $newCert = $request.CreateSelfSigned($now.AddMinutes(-5), $now.AddYears(2))
        $raw = $newCert.Export([X509ContentType]::Pfx, '')
        $protectedKey = [ProtectedData]::Protect($raw, $null, $scope)
    } finally {
        if ($raw) { [Array]::Clear($raw, 0, $raw.Length) }
        if ($newCert) { $newCert.Dispose() }
        $rsa.Dispose()
    }

    # Publish the DPAPI blob atomically. A concurrent builder cannot overwrite
    # a key that has already been used to sign a package.
    $temp = $key + '.' + [Guid]::NewGuid().ToString('N')
    try {
        [IO.File]::WriteAllBytes($temp, $protectedKey)
        [IO.File]::Move($temp, $key)
    } finally {
        [IO.File]::Delete($temp)
    }
}

try {
    $pfx = [ProtectedData]::Unprotect([IO.File]::ReadAllBytes($key), $null, $scope)
    $cert = [X509Certificate2]::new($pfx, '', [X509KeyStorageFlags]::EphemeralKeySet)
    if (!$cert.HasPrivateKey -or $cert.NotAfter -lt [DateTime]::Now) {
        throw 'The local code signing key is missing or expired. Rotate the project key explicitly.'
    }
    $signature = Set-AuthenticodeSignature -LiteralPath $env:RSI_SIGN_FILE -Certificate $cert -HashAlgorithm SHA256 -IncludeChain Signer
    if ($signature.SignerCertificate.Thumbprint -ne $cert.Thumbprint) {
        throw "Signing failed: $($signature.StatusMessage)"
    }
    # The Rust host independently verifies the package and compares this fingerprint.
    [BitConverter]::ToString([SHA256]::Create().ComputeHash($cert.RawData)).Replace('-', '').ToLowerInvariant()
} finally {
    if ($pfx) { [Array]::Clear($pfx, 0, $pfx.Length) }
    if ($cert) { $cert.Dispose() }
}
